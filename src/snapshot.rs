//! A development aid for checking the interface without touching it:
//! `RTEAMS_SNAPSHOT=out.png` saves a picture of the window once the open
//! chat and its pictures have loaded, then quits.
//!
//! - `RTEAMS_CHAT=name` opens the chat whose name contains `name`.
//! - `RTEAMS_SIZE=1400x900` sets the window size.
//! - `RTEAMS_DRAFT=text` types `text` (`\n` breaks lines) in the composer.
//! - `RTEAMS_SEND=text` sends `text` to the open chat (a real message:
//!   use your own chat).
//! - `RTEAMS_WAIT=seconds` waits that long once ready before the picture,
//!   to watch what arrives live meanwhile.
//! - `RTEAMS_HOVER=id` draws the message `id` (`last` for the newest) as
//!   if the pointer were on it, with its toolbar.
//! - `RTEAMS_IMAGE=path` sends the image at `path` to the open chat (a
//!   real message too); `RTEAMS_PASTE=path` sends it as if pasted.
//! - `RTEAMS_SHOW=view` opens `me-menu` (your picture's menu), `emoji`
//!   (the composer's emoji), `edit` (editing your newest message),
//!   `reply` (answering the newest message), `chat-menu` (the open chat's
//!   options), `message-menu` (the hovered message's menu, with
//!   `RTEAMS_HOVER`), `reactions` (its other reactions), `activity` (the
//!   Activity feed), `new:name` (starting a chat, looking for `name`),
//!   `hide` (hides the open chat, for real) or
//!   `filter:unread|meetings|unmuted` (a chat list filter).
//!
//! The window opens without taking the keyboard focus.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app::App;
use crate::state::{Filter, Status};

pub struct Snapshot {
    path: PathBuf,
    chat: Option<String>,
    draft: Option<String>,
    send: Option<String>,
    image: Option<PathBuf>,
    paste: Option<PathBuf>,
    show: Option<String>,
    hover: Option<String>,
    wait: f64,
    prepared: bool,
    settled_since: Option<f64>,
    requested: bool,
    done: Arc<AtomicBool>,
}

pub fn size() -> Option<[f32; 2]> {
    let value = std::env::var("RTEAMS_SIZE").ok()?;
    let (w, h) = value.split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

pub fn enabled() -> bool {
    std::env::var_os("RTEAMS_SNAPSHOT").is_some()
}

impl Snapshot {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("RTEAMS_SNAPSHOT")?;
        Some(Self {
            path: PathBuf::from(path),
            chat: std::env::var("RTEAMS_CHAT").ok(),
            draft: std::env::var("RTEAMS_DRAFT").ok().map(|text| text.replace("\\n", "\n")),
            send: std::env::var("RTEAMS_SEND").ok().map(|text| text.replace("\\n", "\n")),
            image: std::env::var_os("RTEAMS_IMAGE").map(PathBuf::from),
            paste: std::env::var_os("RTEAMS_PASTE").map(PathBuf::from),
            show: std::env::var("RTEAMS_SHOW").ok(),
            hover: std::env::var("RTEAMS_HOVER").ok(),
            wait: std::env::var("RTEAMS_WAIT").ok().and_then(|s| s.parse().ok()).unwrap_or(1.5),
            prepared: false,
            settled_since: None,
            requested: false,
            done: Arc::default(),
        })
    }

    /// Once per frame, after the interface is drawn.
    pub fn tick(&mut self, app: &mut App, ctx: &egui::Context) {
        if self.done.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let now = ctx.input(|input| input.time);
        let pending = app.images.pending();
        let Some(state) = app.state.as_mut() else {
            // The sign-in screen: picture it as it is.
            self.settle(now, true, ctx);
            return;
        };
        if state.status != Status::Ready {
            self.settled_since = None;
            return;
        }
        if !self.prepared {
            self.prepared = true;
            if let Some(name) = self.chat.clone() {
                let name = name.to_lowercase();
                let found = state
                    .chats
                    .iter()
                    .find(|chat| state.title(chat).to_lowercase().contains(&name))
                    .map(|chat| chat.id.clone());
                match found {
                    Some(id) => state.open(&id),
                    None => log::warn!("snapshot: no chat named {name}"),
                }
            }
            match self.show.as_deref() {
                Some("filter:unread") => state.filter = Some(Filter::Unread),
                Some("filter:meetings") => state.filter = Some(Filter::Meetings),
                Some("filter:unmuted") => state.filter = Some(Filter::Unmuted),
                Some("activity") => state.open_activity(),
                Some(view) if view.starts_with("new:") => {
                    state.start_new_chat();
                    if let Some(new_chat) = state.new_chat.as_mut() {
                        new_chat.query = view["new:".len()..].to_owned();
                    }
                    state.search_people();
                }
                _ => {}
            }
        }
        let Some(current) = state.current.clone() else {
            self.settle(now, !pending, ctx);
            return;
        };
        let loaded = state.histories.get(&current).is_some_and(|h| h.loaded);
        if !loaded {
            self.settled_since = None;
            return;
        }
        if let Some(draft) = self.draft.take() {
            state.drafts.insert(current.clone(), draft);
        }
        if self.show.as_deref() == Some("reply")
            && !state.replying.contains_key(&current)
            && let Some(newest) = state
                .histories
                .get(&current)
                .and_then(|h| h.messages.iter().rev().find(|m| m.is_bubble()))
                .map(|m| m.id.clone())
        {
            // Before sending, so what is sent answers the newest message.
            state.reply_to(&current, &newest);
        }
        if let Some(text) = self.send.take() {
            state.send(&current, &text);
        }
        if let Some(path) = self.image.take() {
            state.send_image(&current, &path);
        }
        if let Some(path) = self.paste.take() {
            match image::open(&path) {
                Ok(picture) => {
                    let picture = picture.to_rgba8();
                    let size = [picture.width() as usize, picture.height() as usize];
                    state.send_pasted_image(&current, &egui::ColorImage::from_rgba_unmultiplied(size, &picture));
                }
                Err(error) => log::error!("snapshot: {error}"),
            }
        }
        if self.show.as_deref() == Some("hide") {
            self.show = None;
            state.hide(&current);
            self.settle(now, true, ctx);
            return;
        }
        // Wait for what was sent to arrive.
        if state
            .histories
            .get(&current)
            .is_some_and(|h| h.messages.iter().any(|m| m.delivery == crate::model::Delivery::Sending))
        {
            self.settled_since = None;
            return;
        }
        let newest = state
            .histories
            .get(&current)
            .and_then(|h| h.messages.iter().rev().find(|m| m.is_bubble()))
            .map(|m| m.id.clone())
            .unwrap_or_default();
        let hovered = self.hover.as_ref().map(|hover| if hover == "last" { newest.clone() } else { hover.clone() });
        if let Some(id) = &hovered {
            ctx.data_mut(|data| data.insert_temp(crate::ui::message::forced_hover_id(), id.clone()));
        }
        match self.show.as_deref() {
            Some("chat-menu") => egui::Popup::open_id(ctx, egui::Id::unique(("chat-options", &current))),
            Some("message-menu") if let Some(id) = &hovered => {
                egui::Popup::open_id(ctx, egui::Id::unique(("message-menu", &current, id)))
            }
            Some("reactions") if let Some(id) = &hovered => {
                egui::Popup::open_id(ctx, egui::Id::unique(("message-reactions", &current, id)))
            }
            // `Popup::menu`'s id for the picture's response.
            Some("me-menu") => egui::Popup::open_id(ctx, egui::Id::unique("me-avatar").with("popup")),
            Some("emoji") => egui::Popup::open_id(ctx, egui::Id::unique(("emoji-popup", &current))),
            Some("edit") if state.editing.is_none() => {
                let me = state.me.mri.clone();
                if let Some(id) = state
                    .histories
                    .get(&current)
                    .and_then(|h| h.messages.iter().rev().find(|m| m.from == me && m.is_bubble()))
                    .map(|m| m.id.clone())
                {
                    state.start_edit(&current, &id);
                }
            }
            _ => {}
        }
        let users_known = state.users.len() > 1;
        self.settle(now, !pending && users_known && app.images.ready(), ctx);
    }

    fn settle(&mut self, now: f64, ready: bool, ctx: &egui::Context) {
        if !ready {
            self.settled_since = None;
            return;
        }
        let since = *self.settled_since.get_or_insert(now);
        if self.requested || now - since < self.wait {
            return;
        }
        self.requested = true;
        let path = self.path.clone();
        let done = self.done.clone();
        let repaint = ctx.clone();
        ctx.request_screenshot(move |image: Arc<egui::ColorImage>| {
            let [width, height] = image.resolution();
            let pixels: Vec<u8> = image
                .pixels()
                .iter()
                .flat_map(|pixel| pixel.to_srgba_unmultiplied())
                .collect();
            match image::RgbaImage::from_raw(width as u32, height as u32, pixels) {
                Some(picture) => {
                    if let Err(error) = picture.save(&path) {
                        log::error!("snapshot: {error}");
                    }
                }
                None => log::error!("snapshot: bad image size"),
            }
            done.store(true, Ordering::Release);
            repaint.request_repaint();
        });
    }
}
