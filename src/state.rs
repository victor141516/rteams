//! The signed-in account's state: people, chats, the messages loaded so
//! far, what is being typed, and the backend it all comes from.

use std::collections::HashMap;

use crate::auth::Account;
use crate::backend::{Backend, Command, Event, Image};
use crate::html::{Mention, Reply};
use crate::images::RemoteImages;
use crate::model::{Activity, Chat, ChatKind, Delivery, Message, User};
use crate::teams::api::{Outgoing, Presence};

/// Which app of the rail is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum App {
    #[default]
    Chat,
    Activity,
}

/// Starting a chat: the person being looked for, and who was picked.
#[derive(Default)]
pub struct NewChat {
    pub query: String,
    /// The query the results are for.
    pub searched: String,
    pub results: Vec<User>,
    pub picked: Option<User>,
}

/// Images picked to send, and the chat they go to.
type Picked = (String, Vec<std::path::PathBuf>);

/// How often the people in your chats' availability is asked again.
const PRESENCE_EVERY: f64 = 60.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Ready,
    /// The account must sign in again.
    SignedOut(String),
    Failed(String),
}

/// A chat's history as far as it has loaded.
#[derive(Default)]
pub struct History {
    /// Oldest first.
    pub messages: Vec<Message>,
    pub older: Option<String>,
    pub loading: bool,
    pub loading_older: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

/// The chat list's quick filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Unread,
    Meetings,
    Unmuted,
}

pub struct State {
    backend: Backend,
    pub status: Status,
    pub me: User,
    pub users: HashMap<String, User>,
    pub chats: Vec<Chat>,
    pub histories: HashMap<String, History>,
    pub current: Option<String>,
    pub drafts: HashMap<String, String>,
    /// Who is typing where, until when (`ctx` time).
    pub typing: HashMap<String, (String, f64)>,
    pub live: bool,
    pub filter: Option<Filter>,
    /// The chat list's search text, when its search box is open.
    pub search: Option<String>,
    /// The message being edited in the composer: chat and id.
    pub editing: Option<(String, String)>,
    /// The latest failure to tell the person about, and when it happened.
    pub notice: Option<(String, f64)>,
    pub favorites_open: bool,
    pub chats_open: bool,
    pub app: App,
    pub activity: Vec<Activity>,
    pub activity_loaded: bool,
    pub presence: HashMap<String, Presence>,
    /// The chat being started, shown instead of an open chat.
    pub new_chat: Option<NewChat>,
    /// The message the composer of a chat answers.
    pub replying: HashMap<String, Reply>,
    /// The people picked from the composer's `@` list, per chat.
    pub mentions: HashMap<String, Vec<Mention>>,
    /// The chat marked unread while open: it stays unread until opened
    /// again.
    marked_unread: Option<String>,
    /// Images picked in the file dialog (which runs on its own thread), and
    /// the chat they go to.
    picked: (std::sync::mpsc::Sender<Picked>, std::sync::mpsc::Receiver<Picked>),
    presence_at: f64,
    /// The middle tier pictures of people come from.
    middle_tier: Option<String>,
    /// When you last told the open chat you were typing.
    typing_sent: f64,
    /// Whether the window has the focus (messages arriving in the open
    /// chat are read only then).
    focused: bool,
    now: f64,
}

impl State {
    pub fn new(account: Account, runtime: &tokio::runtime::Handle, ctx: &egui::Context) -> Self {
        Self {
            backend: Backend::start(account, runtime, ctx.clone()),
            status: Status::Connecting,
            me: User::default(),
            users: HashMap::new(),
            chats: Vec::new(),
            histories: HashMap::new(),
            current: None,
            drafts: HashMap::new(),
            typing: HashMap::new(),
            live: false,
            filter: None,
            search: None,
            editing: None,
            notice: None,
            favorites_open: true,
            chats_open: true,
            app: App::Chat,
            activity: Vec::new(),
            activity_loaded: false,
            presence: HashMap::new(),
            new_chat: None,
            replying: HashMap::new(),
            mentions: HashMap::new(),
            marked_unread: None,
            picked: std::sync::mpsc::channel(),
            presence_at: f64::NEG_INFINITY,
            middle_tier: None,
            typing_sent: 0.0,
            focused: true,
            now: 0.0,
        }
    }

    /// Applies what the backend reported since the last frame.
    pub fn poll(&mut self, ctx: &egui::Context, images: &RemoteImages) {
        self.now = ctx.input(|input| input.time);
        self.focused = ctx.input(|input| input.focused);
        while let Ok(event) = self.backend.events.try_recv() {
            self.event(event, images);
        }
        while let Ok((chat, paths)) = self.picked.1.try_recv() {
            for path in paths {
                self.send_image(&chat, &path);
            }
        }
        // What is on screen while the window has the focus is read.
        if self.focused
            && let Some(chat) = self.current.clone()
        {
            self.mark_read(&chat);
        }
        let now = self.now;
        if self.status == Status::Ready && now - self.presence_at > PRESENCE_EVERY {
            self.presence_at = now;
            self.ask_presence();
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(PRESENCE_EVERY));
        self.typing.retain(|_, (_, until)| *until > now);
        if let Some(until) = self.typing.values().map(|(_, until)| *until).reduce(f64::min) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.1)));
        }
    }

    fn event(&mut self, event: Event, images: &RemoteImages) {
        match event {
            Event::Ready { me, chats, favorites } => {
                self.me = me.clone();
                self.users.insert(me.mri.clone(), me);
                self.set_chats(chats, &favorites);
                self.status = Status::Ready;
                if self.current.is_none()
                    && let Some(first) = self.sorted_chats().first().map(|chat| chat.id.clone())
                {
                    self.open(&first);
                }
            }
            Event::Chats { chats, favorites } => self.set_chats(chats, &favorites),
            Event::Messages { chat, messages, older, was_older } => {
                let history = self.histories.entry(chat.clone()).or_default();
                history.loading = false;
                history.loading_older = false;
                history.loaded = true;
                history.error = None;
                history.older = older;
                if was_older {
                    let mut merged = messages;
                    merged.retain(|m| !history.messages.iter().any(|old| old.id == m.id));
                    merged.append(&mut history.messages);
                    history.messages = merged;
                } else {
                    // Keep messages still being sent.
                    let pending: Vec<Message> = history
                        .messages
                        .drain(..)
                        .filter(|m| m.delivery != Delivery::Sent && !messages.iter().any(|n| n.client_id == m.client_id))
                        .collect();
                    history.messages = messages;
                    history.messages.extend(pending);
                }
                let senders: Vec<String> = history.messages.iter().map(|m| m.from.clone()).collect();
                self.want_users(senders);
                if let Some(newest) = self.histories[&chat].messages.iter().rev().find(|m| m.delivery == Delivery::Sent).cloned()
                    && let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat)
                {
                    entry.bump(&newest);
                }
            }
            Event::MessagesFailed { chat, error } => {
                let history = self.histories.entry(chat).or_default();
                history.loading = false;
                history.loading_older = false;
                history.error = Some(error);
            }
            Event::Message { chat, message, update } => self.arrived(chat, message, update),
            Event::Horizon { chat, horizon } => {
                if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
                    entry.horizon = entry.horizon.max(horizon);
                    if entry.last.as_ref().is_none_or(|last| last.time <= entry.horizon) || horizon >= entry.activity {
                        entry.read = true;
                    }
                }
            }
            Event::Typing { chat, from, name } => {
                let name = self.users.get(&from).map_or(name, |user| user.display_name.clone());
                self.typing.insert(chat, (name, self.now + 6.0));
            }
            Event::Sent { chat, client_id, id } => {
                if let Some(history) = self.histories.get_mut(&chat)
                    && let Some(message) = history.messages.iter_mut().find(|m| m.client_id == client_id)
                {
                    message.id = id;
                    message.delivery = Delivery::Sent;
                }
            }
            Event::ChatStarted { mri, chat, client_id, id } => {
                // The first message moves from the chat being started to the
                // chat it made, which opens.
                let mut history = self.histories.remove(&format!("new:{mri}")).unwrap_or_default();
                if let Some(message) = history.messages.iter_mut().find(|m| m.client_id == client_id) {
                    message.id = id;
                    message.delivery = Delivery::Sent;
                }
                history.loaded = true;
                self.histories.insert(chat.clone(), history);
                if self.new_chat.as_ref().and_then(|n| n.picked.as_ref()).is_some_and(|user| user.mri == mri) {
                    self.new_chat = None;
                    self.current = Some(chat);
                }
            }
            Event::SearchResults { query, users } => {
                if let Some(new_chat) = self.new_chat.as_mut()
                    && new_chat.query.trim() == query
                {
                    new_chat.searched = query;
                    new_chat.results = users.into_iter().filter(|user| user.mri != self.me.mri).collect();
                }
            }
            Event::Presence(entries) => self.presence.extend(entries),
            Event::Activity(items) => {
                self.activity = items;
                self.activity.sort_by_key(|item| std::cmp::Reverse(item.time));
                self.activity_loaded = true;
                let people: Vec<String> = self.activity.iter().map(|item| item.from.clone()).collect();
                self.want_users(people);
            }
            Event::ActivityItem(item) => {
                self.want_users(vec![item.from.clone()]);
                self.activity.retain(|old| old.id != item.id);
                self.activity.insert(0, item);
            }
            Event::SendFailed { chat, client_id, error } => {
                if let Some(history) = self.histories.get_mut(&chat)
                    && let Some(message) = history.messages.iter_mut().find(|m| m.client_id == client_id)
                {
                    message.delivery = Delivery::Failed;
                }
                self.notice = Some((format!("Couldn't send: {error}"), self.now));
            }
            Event::Users(users) => {
                for user in users {
                    self.users.insert(user.mri.clone(), user);
                }
            }
            Event::ImageAuth(auth) => {
                self.middle_tier = Some(auth.middle_tier.clone());
                images.set_credentials(auth);
            }
            Event::Live(live) => {
                if live && !self.live {
                    // Back after a gap: fetch what arrived meanwhile.
                    self.backend.send(Command::Chats);
                    if let Some(chat) = self.current.clone() {
                        self.backend.send(Command::Messages { chat, older: None });
                    }
                }
                self.live = live;
            }
            Event::Account(account) => {
                if let Err(error) = crate::auth::save(&account) {
                    log::error!("saving the account: {error:#}");
                }
            }
            Event::SignedOut(reason) => self.status = Status::SignedOut(reason),
            Event::Error(error) => {
                if self.status == Status::Connecting {
                    self.status = Status::Failed(error.clone());
                }
                self.notice = Some((error, self.now));
            }
        }
    }

    fn set_chats(&mut self, chats: Vec<Chat>, favorites: &[String]) {
        let notes = self
            .chats
            .iter()
            .find(|chat| chat.kind == ChatKind::Notes)
            .cloned()
            .unwrap_or_else(|| Chat::notes(&self.me.mri));
        self.chats = chats;
        if !self.chats.iter().any(|chat| chat.kind == ChatKind::Notes) {
            self.chats.push(notes);
        }
        for chat in &mut self.chats {
            chat.favorite = favorites.contains(&chat.id);
        }
        let mut people: Vec<String> = Vec::new();
        for chat in &self.chats {
            people.extend(chat.members.iter().cloned());
        }
        self.want_users(people);
    }

    /// Asks for the profiles of the people among `mris` not known yet.
    fn want_users(&self, mut mris: Vec<String>) {
        mris.retain(|mri| !mri.is_empty() && mri.starts_with("8:") && !self.users.contains_key(mri));
        mris.sort();
        mris.dedup();
        if !mris.is_empty() {
            self.backend.send(Command::Users(mris));
        }
    }

    fn arrived(&mut self, chat: String, message: Message, update: bool) {
        if !self.chats.iter().any(|c| c.id == chat) {
            // A chat that started elsewhere.
            self.backend.send(Command::Chats);
        }
        let from_me = message.from == self.me.mri;
        let open = self.current.as_deref() == Some(chat.as_str());
        if let Some(history) = self.histories.get_mut(&chat) {
            let existing = history
                .messages
                .iter()
                .position(|m| m.id == message.id || (!message.client_id.is_empty() && m.client_id == message.client_id));
            match existing {
                Some(index) => history.messages[index] = message.clone(),
                None if !update => {
                    let at = history.messages.partition_point(|m| m.number() <= message.number());
                    history.messages.insert(at, message.clone());
                }
                None => {}
            }
        }
        self.want_users(vec![message.from.clone()]);
        if update {
            return;
        }
        if !from_me {
            self.typing.remove(&chat);
        }
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.bump(&message);
            entry.hidden = false;
            if !from_me && !(open && self.focused) {
                entry.read = false;
            }
        }
    }

    // --- What the interface asks for

    pub fn open(&mut self, chat: &str) {
        self.current = Some(chat.to_owned());
        self.app = App::Chat;
        self.new_chat = None;
        self.editing = None;
        self.marked_unread = None;
        let history = self.histories.entry(chat.to_owned()).or_default();
        if !history.loading {
            history.loading = true;
            self.backend.send(Command::Messages {
                chat: chat.to_owned(),
                older: None,
            });
        }
    }

    pub fn load_older(&mut self, chat: &str) {
        let Some(history) = self.histories.get_mut(chat) else { return };
        if history.loading_older || history.loading {
            return;
        }
        let Some(older) = history.older.clone() else { return };
        history.loading_older = true;
        self.backend.send(Command::Messages {
            chat: chat.to_owned(),
            older: Some(older),
        });
    }

    /// Marks the chat read up to its newest message (once it has loaded).
    fn mark_read(&mut self, chat: &str) {
        if self.marked_unread.as_deref() == Some(chat) {
            return;
        }
        let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) else { return };
        let newest = self
            .histories
            .get(chat)
            .and_then(|h| h.messages.iter().rev().find(|m| m.delivery == Delivery::Sent));
        let was_unread = !entry.read;
        entry.read = true;
        if let Some(newest) = newest
            && (was_unread || newest.number() > entry.horizon)
        {
            entry.horizon = newest.number();
            self.backend.send(Command::MarkRead {
                chat: chat.to_owned(),
                id: newest.id.clone(),
                client_id: newest.client_id.clone(),
            });
            if was_unread {
                // A "Mark as unread" from Teams leaves a bookmark.
                self.backend.send(Command::Bookmark {
                    chat: chat.to_owned(),
                    from: None,
                });
            }
        }
    }

    /// "Mark as unread": from the message `from` on, or from the newest.
    pub fn mark_unread(&mut self, chat: &str, from: Option<&str>) {
        let history = self.histories.get(chat);
        let message = match from {
            Some(id) => history.and_then(|h| h.messages.iter().find(|m| m.id == id)),
            None => history.and_then(|h| h.messages.iter().rev().find(|m| m.delivery == Delivery::Sent)),
        };
        let bookmark = match message {
            Some(message) => (message.id.clone(), message.client_id.clone()),
            None => match self.chat(chat).and_then(|c| c.last.as_ref()) {
                Some(last) => (last.time.to_string(), String::new()),
                None => return,
            },
        };
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.read = false;
        }
        if self.current.as_deref() == Some(chat) {
            self.marked_unread = Some(chat.to_owned());
        }
        self.backend.send(Command::Bookmark {
            chat: chat.to_owned(),
            from: Some(bookmark),
        });
    }

    /// "Mark as read" from the chat's menu.
    pub fn mark_read_now(&mut self, chat: &str) {
        if self.marked_unread.as_deref() == Some(chat) {
            self.marked_unread = None;
        }
        if self.histories.get(chat).is_some_and(|h| h.loaded) {
            self.mark_read(chat);
        } else if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.read = true;
            self.backend.send(Command::Bookmark {
                chat: chat.to_owned(),
                from: None,
            });
        }
    }

    pub fn set_favorite(&mut self, chat: &str, favorite: bool) {
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.favorite = favorite;
        }
        self.backend.send(Command::Favorite {
            chat: chat.to_owned(),
            add: favorite,
        });
    }

    /// Hides the chat and its history until its next message, as Teams'
    /// "Hide".
    pub fn hide(&mut self, chat: &str) {
        let at = chrono::Utc::now().timestamp_millis();
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.hidden = true;
            entry.history_hidden = at;
        }
        if self.current.as_deref() == Some(chat) {
            self.current = None;
        }
        self.backend.send(Command::Hide {
            chat: chat.to_owned(),
            at,
        });
    }

    pub fn set_muted(&mut self, chat: &str, muted: bool) {
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.muted = muted;
        }
        self.backend.send(Command::Mute {
            chat: chat.to_owned(),
            muted,
        });
    }

    /// Asks for the availability of the people in your chats.
    fn ask_presence(&self) {
        let mut people: Vec<String> = self
            .chats
            .iter()
            .filter(|chat| !chat.hidden)
            .flat_map(|chat| chat.members.iter().cloned())
            .collect();
        people.push(self.me.mri.clone());
        people.sort();
        people.dedup();
        people.retain(|mri| mri.starts_with("8:"));
        if !people.is_empty() {
            self.backend.send(Command::Presence(people));
        }
    }

    pub fn open_activity(&mut self) {
        self.app = App::Activity;
        if !self.activity_loaded {
            self.backend.send(Command::Activity);
        }
    }

    /// Starts a chat: the To field and its search.
    pub fn start_new_chat(&mut self) {
        self.app = App::Chat;
        self.new_chat = Some(NewChat::default());
    }

    /// Looks for people as the To field changes.
    pub fn search_people(&mut self) {
        let Some(new_chat) = self.new_chat.as_ref() else { return };
        let query = new_chat.query.trim().to_owned();
        if query.chars().count() >= 2 && query != new_chat.searched {
            self.backend.send(Command::SearchUsers(query));
        }
    }

    /// Picks someone in the To field: their chat opens when you have one.
    pub fn pick_person(&mut self, user: User) {
        self.users.entry(user.mri.clone()).or_insert_with(|| user.clone());
        let existing = self
            .chats
            .iter()
            .find(|chat| chat.kind == ChatKind::OneOnOne && chat.members.contains(&user.mri))
            .map(|chat| chat.id.clone());
        match existing {
            Some(chat) => {
                self.new_chat = None;
                self.open(&chat);
            }
            None => {
                if let Some(new_chat) = self.new_chat.as_mut() {
                    new_chat.picked = Some(user);
                    new_chat.results.clear();
                }
            }
        }
    }

    /// The chat being started's first message.
    pub fn send_first(&mut self, text: &str) {
        let Some(user) = self.new_chat.as_ref().and_then(|n| n.picked.clone()) else { return };
        let key = format!("new:{}", user.mri);
        let (message, outgoing) = self.outgoing(&key, text);
        self.histories.entry(key).or_default().messages.push(message.clone());
        self.backend.send(Command::StartChat {
            mri: user.mri,
            outgoing,
            client_id: message.client_id,
        });
    }

    /// Answers `id` from the composer of `chat`.
    pub fn reply_to(&mut self, chat: &str, id: &str) {
        let Some(message) = self.histories.get(chat).and_then(|h| h.messages.iter().find(|m| m.id == id)) else {
            return;
        };
        let crate::model::Body::Rich(blocks) = &message.body else { return };
        let mut preview = blocks
            .iter()
            .filter(|block| !matches!(block, crate::html::Block::Reply(_)))
            .map(crate::html::plain_block)
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_owned();
        if preview.is_empty() {
            // Teams quotes a picture alone as "Image".
            preview = "Image".to_owned();
        }
        let name = match self.users.get(&message.from) {
            Some(user) => user.display_name.clone(),
            None => message.name.clone(),
        };
        self.replying.insert(
            chat.to_owned(),
            Reply {
                id: message.id.clone(),
                name,
                mri: message.from.clone(),
                time: message.time,
                preview: preview.chars().take(200).collect(),
            },
        );
    }

    /// Opens the file dialog for images to send to `chat`.
    pub fn pick_images(&self, ctx: &egui::Context, chat: &str) {
        let sender = self.picked.0.clone();
        let ctx = ctx.clone();
        let chat = chat.to_owned();
        std::thread::spawn(move || {
            if let Some(paths) = rfd::FileDialog::new()
                .set_title("Send images")
                .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                .pick_files()
            {
                let _ = sender.send((chat, paths));
                ctx.request_repaint();
            }
        });
    }

    /// Sends an image pasted from the clipboard.
    pub fn send_pasted_image(&mut self, chat: &str, image: &egui::ColorImage) {
        let [width, height] = image.resolution();
        let pixels: Vec<u8> = image.pixels().iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
        let mut png = Vec::new();
        let encoded = image::RgbaImage::from_raw(width as u32, height as u32, pixels)
            .map(|picture| picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png));
        match encoded {
            Some(Ok(())) => self.send_image_bytes(chat, "image.png".to_owned(), png, width as u32, height as u32),
            _ => self.notice = Some(("Couldn't read the pasted image".to_owned(), self.now)),
        }
    }

    /// Sends an image file (answering the message being replied to).
    pub fn send_image(&mut self, chat: &str, path: &std::path::Path) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.notice = Some((format!("Couldn't read {}: {error}", path.display()), self.now));
                return;
            }
        };
        let (width, height) = match image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()
            .and_then(|reader| reader.into_dimensions().ok())
        {
            Some(size) => size,
            None => {
                self.notice = Some((format!("{} isn't an image rteams can send", path.display()), self.now));
                return;
            }
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "image.png".into());
        self.send_image_bytes(chat, name, bytes, width, height);
    }

    /// Sends an image (answering the message being replied to), shown as
    /// "Sending …" until it is up.
    fn send_image_bytes(&mut self, chat: &str, name: String, bytes: Vec<u8>, width: u32, height: u32) {
        let (mut message, outgoing) = self.outgoing(chat, "");
        if let crate::model::Body::Rich(blocks) = &mut message.body {
            blocks.insert(0, crate::html::Block::Paragraph(vec![crate::html::Span {
                text: format!("Sending {name}…"),
                style: crate::html::Style { italic: true, ..Default::default() },
            }]));
        }
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.bump(&message);
        }
        self.histories.entry(chat.to_owned()).or_default().messages.push(message.clone());
        self.backend.send(Command::SendImage {
            chat: chat.to_owned(),
            outgoing,
            client_id: message.client_id,
            image: Image { name, bytes, width, height },
        });
    }

    /// A message from the composer of `chat`, with its reply and mentions,
    /// as shown while it is sent and as the service takes it.
    fn outgoing(&mut self, chat: &str, text: &str) -> (Message, Outgoing) {
        let reply = self.replying.remove(chat);
        let mentions: Vec<Mention> = self
            .mentions
            .remove(chat)
            .unwrap_or_default()
            .into_iter()
            .filter(|mention| text.contains(&format!("@{}", mention.name)))
            .collect();
        let html = crate::html::compose_with(text.trim(), reply.as_ref(), &mentions);
        let now = chrono::Utc::now().timestamp_millis();
        let client_id = format!("{now}{}", now % 997);
        let message = Message {
            id: client_id.clone(),
            client_id,
            from: self.me.mri.clone(),
            name: self.me.display_name.clone(),
            time: now,
            edited: None,
            body: crate::model::Body::Rich(crate::html::parse(&html)),
            reactions: Vec::new(),
            files: Vec::new(),
            links: Vec::new(),
            delivery: Delivery::Sending,
        };
        let outgoing = Outgoing {
            mentions: if mentions.is_empty() { String::new() } else { crate::html::mentions_property(&mentions) },
            link: crate::html::first_link(text).map(str::to_owned),
            html,
            objects: Vec::new(),
        };
        (message, outgoing)
    }

    /// Sends what was typed, or saves the edit of a message.
    pub fn send(&mut self, chat: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if let Some((edit_chat, id)) = self.editing.take()
            && edit_chat == chat
        {
            let html = crate::html::compose(text);
            if let Some(history) = self.histories.get_mut(chat)
                && let Some(message) = history.messages.iter_mut().find(|m| m.id == id)
            {
                message.body = crate::model::Body::Rich(crate::html::parse(&html));
                message.edited = Some(chrono::Utc::now().timestamp_millis());
            }
            self.backend.send(Command::Edit {
                chat: chat.to_owned(),
                id,
                html,
            });
            return;
        }
        let (message, outgoing) = self.outgoing(chat, text);
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.bump(&message);
        }
        let client_id = message.client_id.clone();
        self.histories.entry(chat.to_owned()).or_default().messages.push(message);
        self.backend.send(Command::Send {
            chat: chat.to_owned(),
            outgoing,
            client_id,
        });
    }

    /// Tells the chat you are typing, at most every few seconds.
    pub fn typed(&mut self, chat: &str) {
        if self.now - self.typing_sent > 4.0 {
            self.typing_sent = self.now;
            self.backend.send(Command::Typing { chat: chat.to_owned() });
        }
    }

    pub fn delete(&mut self, chat: &str, id: &str) {
        if let Some(history) = self.histories.get_mut(chat)
            && let Some(message) = history.messages.iter_mut().find(|m| m.id == id)
        {
            message.body = crate::model::Body::Deleted;
            message.reactions.clear();
        }
        self.backend.send(Command::Delete {
            chat: chat.to_owned(),
            id: id.to_owned(),
        });
    }

    /// Adds your reaction `key` to the message, or takes it back.
    pub fn toggle_reaction(&mut self, chat: &str, id: &str, key: &str) {
        let me = self.me.mri.clone();
        let Some(history) = self.histories.get_mut(chat) else { return };
        let Some(message) = history.messages.iter_mut().find(|m| m.id == id) else { return };
        let add = !message
            .reactions
            .iter()
            .any(|r| r.key == key && r.users.contains(&me));
        if add {
            match message.reactions.iter_mut().find(|r| r.key == key) {
                Some(reaction) => reaction.users.push(me),
                None => message.reactions.push(crate::model::Reaction {
                    key: key.to_owned(),
                    users: vec![me],
                }),
            }
        } else {
            for reaction in &mut message.reactions {
                if reaction.key == key {
                    reaction.users.retain(|user| *user != me);
                }
            }
            message.reactions.retain(|r| !r.users.is_empty());
        }
        self.backend.send(Command::React {
            chat: chat.to_owned(),
            id: id.to_owned(),
            key: key.to_owned(),
            add,
        });
    }

    /// Starts editing your message in the composer.
    pub fn start_edit(&mut self, chat: &str, id: &str) {
        let Some(message) = self
            .histories
            .get(chat)
            .and_then(|h| h.messages.iter().find(|m| m.id == id))
        else {
            return;
        };
        let crate::model::Body::Rich(blocks) = &message.body else { return };
        let text = blocks
            .iter()
            .map(crate::html::plain_block)
            .collect::<Vec<_>>()
            .join("\n");
        self.drafts.insert(chat.to_owned(), text);
        self.editing = Some((chat.to_owned(), id.to_owned()));
    }

    pub fn cancel_edit(&mut self) {
        if let Some((chat, _)) = self.editing.take() {
            self.drafts.remove(&chat);
        }
    }

    // --- Reading

    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    pub fn name_of(&self, mri: &str) -> String {
        self.users
            .get(mri)
            .map(|user| user.display_name.clone())
            .unwrap_or_else(|| crate::model::short_id(mri).to_owned())
    }

    /// Someone's picture, once their profile is here (until then their
    /// initials stand in).
    pub fn picture(&self, mri: &str) -> Option<String> {
        self.picture_of(self.users.get(mri)?)
    }

    /// The picture of `user`, once the middle tier is known.
    pub fn picture_of(&self, user: &User) -> Option<String> {
        let middle_tier = self.middle_tier.as_deref()?;
        Some(crate::teams::api::picture_url(
            middle_tier,
            &user.mri,
            &user.display_name,
            user.image_uri.as_deref(),
        ))
    }

    /// A chat's name as the list and the header show it.
    pub fn title(&self, chat: &Chat) -> String {
        match chat.kind {
            ChatKind::Notes => format!("{} (You)", self.me.display_name),
            _ if chat.title.is_some() => chat.title.clone().unwrap_or_default(),
            _ => {
                let names: Vec<String> = chat
                    .others(&self.me.mri)
                    .map(|mri| self.name_of(mri))
                    .collect();
                if names.is_empty() {
                    "Chat".to_owned()
                } else {
                    names.join(", ")
                }
            }
        }
    }

    /// The person a one-on-one chat is with (yourself in your notes).
    pub fn peer(&self, chat: &Chat) -> Option<String> {
        match chat.kind {
            ChatKind::Notes => Some(self.me.mri.clone()),
            ChatKind::OneOnOne => chat.others(&self.me.mri).next().map(str::to_owned),
            _ => None,
        }
    }

    /// The chats to list, newest first, after the filter and the search.
    pub fn sorted_chats(&self) -> Vec<&Chat> {
        let query = self.search.as_deref().map(str::to_lowercase).unwrap_or_default();
        let mut chats: Vec<&Chat> = self
            .chats
            .iter()
            .filter(|chat| !chat.hidden || chat.favorite)
            .filter(|chat| match self.filter {
                Some(Filter::Unread) => !chat.read,
                Some(Filter::Meetings) => chat.kind == ChatKind::Meeting,
                Some(Filter::Unmuted) => !chat.muted,
                None => true,
            })
            .filter(|chat| query.is_empty() || self.title(chat).to_lowercase().contains(&query))
            .collect();
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.activity));
        chats
    }

    pub fn unread_count(&self) -> usize {
        self.chats.iter().filter(|chat| !chat.read && !chat.hidden).count()
    }

    pub fn now(&self) -> f64 {
        self.now
    }
}
