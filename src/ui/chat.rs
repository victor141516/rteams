//! The open chat: its header with the tabs and call buttons, the messages,
//! who is typing, and the composer.

use egui::{Align2, Color32, CornerRadius, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use super::{chatlist, composer, message, widgets};
use crate::model::{ChatKind, Message};
use crate::state::State;
use crate::theme::{self, Icon};

const HEADER: f32 = 64.0;
/// The space either side of the messages and the composer.
const SIDE: f32 = 36.0;

pub fn show(ui: &mut Ui, state: &mut State, id: &str) {
    let pane = ui.max_rect();
    let Some(chat) = state.chat(id).cloned() else { return };
    header(ui, state, &chat, Rect::from_min_size(pane.min, vec2(pane.width(), HEADER)));
    // Images dropped on the window go to the open chat.
    let dropped: Vec<std::path::PathBuf> = ui.input(|input| input.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
    for path in dropped {
        state.send_image(id, &path);
    }

    let composer_height = composer::height(
        ui,
        state,
        id,
        pane.width() - 2.0 * SIDE - message::BUBBLE_LEFT - message::BUBBLE_RIGHT,
    );
    let typing_height = 22.0;
    let messages = Rect::from_min_max(
        pos2(pane.left(), pane.top() + HEADER + 1.0),
        pos2(pane.right(), pane.bottom() - composer_height - typing_height - 12.0),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(messages));
    child.set_clip_rect(messages);
    message_list(&mut child, state, &chat);

    if let Some((name, _)) = state.typing.get(id) {
        let first = name.split_whitespace().next().unwrap_or(name);
        ui.painter().text(
            pos2(pane.left() + SIDE + 4.0, messages.bottom() + typing_height / 2.0 + 2.0),
            Align2::LEFT_CENTER,
            format!("{first} is typing…"),
            theme::regular(12.0),
            theme::MUTED,
        );
    }
    // Aligned with the bubbles: others' left edge, your right edge.
    let area = Rect::from_min_max(
        pos2(pane.left() + SIDE + message::BUBBLE_LEFT, pane.bottom() - composer_height - 16.0),
        pos2(pane.right() - SIDE - message::BUBBLE_RIGHT, pane.bottom() - 16.0),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    composer::show(&mut child, state, &chat);
}

/// Starting a chat: the To field with people as you type, then the first
/// message.
pub fn show_new(ui: &mut Ui, state: &mut State) {
    let pane = ui.max_rect();
    let header = Rect::from_min_size(pane.min, vec2(pane.width(), HEADER));
    let y = header.center().y;
    ui.painter()
        .text(pos2(header.left() + 34.0, y), Align2::LEFT_CENTER, "To:", theme::regular(14.0), theme::TEXT_LIST);
    let Some(new_chat) = state.new_chat.as_mut() else { return };
    let picked = new_chat.picked.clone();
    let field_left = header.left() + 74.0;
    if let Some(user) = &picked {
        // The person picked, as a chip with an ×.
        let galley = ui.painter().layout_no_wrap(user.display_name.clone(), theme::regular(14.0), theme::TEXT);
        let chip = Rect::from_min_size(pos2(field_left, y - 15.0), vec2(galley.size().x + 64.0, 30.0));
        ui.painter().rect_filled(chip, CornerRadius::same(15), theme::REACTION_BG);
        let face = Rect::from_center_size(pos2(chip.left() + 15.0, y), vec2(24.0, 24.0));
        widgets::paint_avatar(ui, face, state.picture(&user.mri).as_deref(), &user.mri, &user.display_name);
        ui.painter().galley(pos2(chip.left() + 34.0, y - galley.size().y / 2.0), galley, theme::TEXT);
        let close = Rect::from_center_size(pos2(chip.right() - 14.0, y), vec2(20.0, 20.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(close));
        if widgets::icon_button(&mut child, Icon::Dismiss, 12.0, 20.0, theme::MUTED, "Remove").clicked()
            && let Some(new_chat) = state.new_chat.as_mut()
        {
            new_chat.picked = None;
        }
    } else {
        let field = Rect::from_min_max(pos2(field_left, y - 12.0), pos2(header.right() - 24.0, y + 12.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(field));
        let id = egui::Id::unique("new-chat-to");
        let response = child.add(
            egui::TextEdit::singleline(&mut new_chat.query)
                .id(id)
                .frame(egui::Frame::NONE)
                .hint_text(
                    egui::RichText::new("Enter name, email or phone number")
                        .font(theme::regular(14.0))
                        .color(theme::MUTED),
                )
                .font(theme::regular(14.0))
                .text_color(theme::TEXT)
                .desired_width(f32::INFINITY),
        );
        if !response.has_focus() && !ui.memory(|memory| memory.focused().is_some()) {
            response.request_focus();
        }
        if response.changed() {
            state.search_people();
        }
        if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            state.new_chat = None;
            return;
        }
    }
    ui.painter().hline(header.x_range(), header.bottom(), Stroke::new(1.0, theme::DIVIDER));

    let results = state.new_chat.as_ref().map(|n| n.results.clone()).unwrap_or_default();
    if picked.is_none() && !results.is_empty() {
        let list = Rect::from_min_max(
            pos2(pane.left() + 56.0, header.bottom() + 6.0),
            pos2(pane.right() - 76.0, (header.bottom() + 6.0 + 52.0 * results.len() as f32).min(pane.bottom() - 120.0)),
        );
        ui.painter().rect_filled(list, CornerRadius::same(6), theme::BUBBLE);
        let mut child = ui.new_child(UiBuilder::new().max_rect(list));
        child.set_clip_rect(list);
        let mut chosen = None;
        ScrollArea::vertical().id_salt("new-chat-results").show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for user in &results {
                let (rect, response) = ui.allocate_exact_size(vec2(list.width(), 52.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect.shrink(2.0), CornerRadius::same(4), theme::ROW_SELECTED);
                }
                let face = Rect::from_center_size(pos2(rect.left() + 30.0, rect.center().y), vec2(34.0, 34.0));
                let url = crate::teams::api::picture_url(&user.mri, &user.display_name, user.image_uri.as_deref());
                widgets::paint_avatar(ui, face, Some(&url), &user.mri, &user.display_name);
                ui.painter().text(
                    pos2(rect.left() + 58.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &user.display_name,
                    theme::regular(14.0),
                    theme::TEXT,
                );
                if widgets::named(response, &user.display_name)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    chosen = Some(user.clone());
                }
            }
        });
        if let Some(user) = chosen {
            state.pick_person(user);
        }
    }

    let center = pane.center();
    ui.painter().text(
        center + vec2(0.0, -14.0),
        Align2::CENTER_CENTER,
        "You're starting a new conversation",
        theme::semibold(16.0),
        theme::TEXT,
    );
    ui.painter().text(
        center + vec2(0.0, 16.0),
        Align2::CENTER_CENTER,
        "Type your first message below.",
        theme::regular(14.0),
        theme::TEXT_LIST,
    );
    let Some(user) = picked else { return };
    // The first message, once sent, waits here until its chat is made.
    let key = format!("new:{}", user.mri);
    if let Some(history) = state.histories.get(&key) {
        let messages = history.messages.clone();
        let rect = Rect::from_min_max(pos2(pane.left(), pane.top() + HEADER + 24.0), pos2(pane.right(), pane.bottom() - 90.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        let column = Rect::from_min_max(pos2(rect.left() + SIDE, rect.top()), pos2(rect.right() - SIDE, rect.bottom()));
        let chat = crate::model::Chat::draft(&key, &state.me.mri, &user.mri);
        message::list(&mut child, state, &chat, &messages, column);
    }
    let composer_height = composer::height(ui, state, &key, pane.width() - 2.0 * SIDE - message::BUBBLE_LEFT - message::BUBBLE_RIGHT);
    let area = Rect::from_min_max(
        pos2(pane.left() + SIDE + message::BUBBLE_LEFT, pane.bottom() - composer_height - 16.0),
        pos2(pane.right() - SIDE - message::BUBBLE_RIGHT, pane.bottom() - 16.0),
    );
    let chat = crate::model::Chat::draft(&key, &state.me.mri, &user.mri);
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    composer::show(&mut child, state, &chat);
}

fn header(ui: &mut Ui, state: &mut State, chat: &crate::model::Chat, rect: Rect) {
    let y = rect.center().y;
    let avatar = Rect::from_center_size(pos2(rect.left() + 38.0, y), vec2(32.0, 32.0));
    chatlist::chat_avatar(ui, state, chat, avatar, theme::PANE_BG);
    if let Some(mri) = state.peer(chat) {
        let response = ui.interact(avatar, ui.scope_id().with("header-avatar"), Sense::click());
        profile_card(state, &response, &mri);
    }
    let title = state.title(chat);
    let galley = ui.painter().layout_no_wrap(title.clone(), theme::bold(20.0), theme::TEXT);
    let title_left = avatar.right() + 14.0;
    let title_width = galley.size().x.min(rect.width() * 0.45);
    let name = chatlist::truncated(ui, &title, theme::bold(20.0), title_width + 1.0);
    ui.painter().text(pos2(title_left, y), Align2::LEFT_CENTER, name, theme::bold(20.0), theme::TEXT);

    // The Chat tab, the one rteams has, as Teams marks the open tab.
    if chat.kind != ChatKind::Notes {
        let x = title_left + title_width + 14.0;
        let galley = ui.painter().layout_no_wrap("Chat".to_owned(), theme::semibold(14.0), theme::TEXT);
        let width = galley.size().x;
        ui.painter().galley(pos2(x, y - galley.size().y / 2.0), galley, theme::TEXT);
        ui.painter().rect_filled(
            Rect::from_min_size(pos2(x, rect.bottom() - 5.0), vec2(width, 3.0)),
            CornerRadius::same(2),
            theme::ACCENT,
        );
    }

    // The chat's options.
    let more = Rect::from_center_size(pos2(rect.right() - 34.0, y), vec2(32.0, 32.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(more));
    let button = widgets::icon_button(&mut child, Icon::More, 20.0, 32.0, theme::MUTED, "More chat options");
    egui::Popup::menu(&button)
        .id(egui::Id::unique(("chat-options", &chat.id)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| chatlist::chat_menu(ui, state, chat));

    // Who is in a group or meeting chat.
    if chat.kind == ChatKind::Meeting || chat.kind == ChatKind::Group {
        let mut people: Vec<String> = chat.members.iter().map(|mri| state.name_of(mri)).collect();
        if !chat.members.contains(&state.me.mri) {
            people.push(state.me.display_name.clone());
        }
        let count = people.len();
        let r = Rect::from_center_size(pos2(rect.right() - 92.0, y), vec2(48.0, 32.0));
        let response = ui.interact(r, ui.scope_id().with("participants"), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(4), Color32::from_white_alpha(14));
        }
        widgets::paint_icon(ui, Icon::People, pos2(r.left() + 16.0, y), 20.0, theme::MUTED);
        ui.painter().text(
            pos2(r.left() + 30.0, y),
            Align2::LEFT_CENTER,
            count.to_string(),
            theme::semibold(13.0),
            theme::TEXT_LIST,
        );
        widgets::named(response, "Participants").on_hover_text(people.join("\n"));
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, theme::DIVIDER));
}

fn message_list(ui: &mut Ui, state: &mut State, chat: &crate::model::Chat) {
    let id = chat.id.clone();
    let rect = ui.max_rect();
    let history = state.histories.get(&id);
    let loading = history.is_none_or(|h| h.loading && !h.loaded);
    if loading {
        ui.put(
            Rect::from_center_size(rect.center(), vec2(28.0, 28.0)),
            egui::Spinner::new().size(28.0).color(theme::ACCENT),
        );
        return;
    }
    let history = history.expect("checked above");
    if let Some(error) = history.error.clone().filter(|_| history.messages.is_empty()) {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!("Couldn't load the messages: {error}"),
            theme::regular(14.0),
            theme::MUTED,
        );
        return;
    }
    // A chat you hid shows only what came after.
    let messages: Vec<Message> = history
        .messages
        .iter()
        .filter(|message| message.time > chat.history_hidden)
        .cloned()
        .collect();
    let has_older = history.older.is_some() && history.messages.first().is_none_or(|m| m.time > chat.history_hidden);
    let loading_older = history.loading_older;
    let mut wants_older = false;
    let scroll = ScrollArea::vertical()
        .id_salt(("messages", &id))
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let column = Rect::from_min_max(
                pos2(ui.max_rect().left() + SIDE, ui.max_rect().top()),
                pos2(ui.max_rect().left() + width - SIDE, ui.max_rect().bottom()),
            );
            ui.add_space(12.0);
            if has_older {
                ui.vertical_centered(|ui| {
                    if loading_older {
                        ui.add(egui::Spinner::new().size(18.0).color(theme::ACCENT));
                    } else {
                        ui.add_space(18.0);
                    }
                });
            } else {
                intro(ui, state, chat, messages.iter().all(|m| m.body == crate::model::Body::Deleted));
            }
            message::list(ui, state, chat, &messages, column);
            ui.add_space(16.0);
        });
    // Near the top: fetch the page before.
    if has_older && scroll.state.clamped_offset().y < 200.0 && scroll.content_size.y > 0.0 {
        wants_older = true;
    }
    if wants_older {
        state.load_older(&id);
    }
}

/// The top of a chat's history: "Now chatting with …" with someone, and
/// your own chat's "This is your space" or "Start a new conversation".
fn intro(ui: &mut Ui, state: &State, chat: &crate::model::Chat, empty: bool) {
    let Some(mri) = state.peer(chat) else { return };
    let name = state.name_of(&mri);
    let first = name.split_whitespace().next().unwrap_or(&name).to_owned();
    let (title, line) = match chat.kind {
        ChatKind::Notes if empty => (
            "This is your space".to_owned(),
            "This chat is just for you...with you. Use it for drafts, send files to yourself, or get to know chat features a little better.".to_owned(),
        ),
        ChatKind::Notes => ("Start a new conversation".to_owned(), format!("{name} created this chat")),
        _ => (format!("Now chatting with {first}"), format!("{name} is in your contacts")),
    };
    ui.vertical_centered(|ui| {
        if empty {
            ui.add_space((ui.available_height() / 2.0 - 120.0).max(8.0));
        } else {
            ui.add_space(8.0);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
        widgets::paint_avatar(ui, rect, state.picture(&mri).as_deref(), &mri, &name);
        ui.add_space(14.0);
        ui.label(egui::RichText::new(title).font(theme::semibold(if empty { 16.0 } else { 20.0 })).color(theme::TEXT));
        ui.add_space(6.0);
        ui.set_max_width(440.0);
        ui.label(egui::RichText::new(line).font(theme::regular(14.0)).color(theme::TEXT_LIST));
        ui.add_space(24.0);
    });
}

/// Someone's card, opening from their picture: name, email, availability
/// and a button to chat.
pub fn profile_card(state: &mut State, anchor: &egui::Response, mri: &str) {
    let anchor = anchor.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut open_chat = false;
    egui::Popup::menu(&anchor)
        .id(egui::Id::unique(("profile-card", mri)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(300.0);
            let user = state.users.get(mri).cloned().unwrap_or_default();
            let name = if user.display_name.is_empty() { state.name_of(mri) } else { user.display_name.clone() };
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                widgets::paint_avatar(ui, rect, state.picture(mri).as_deref(), mri, &name);
                let presence = state.presence.get(mri).copied();
                if let Some(presence) = presence {
                    widgets::presence_badge(ui, rect.right_bottom() - vec2(8.0, 8.0), 8.0, presence, theme::BUBBLE);
                }
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(&name).font(theme::semibold(16.0)).color(theme::TEXT));
                    if let Some(presence) = presence {
                        ui.label(egui::RichText::new(presence.label()).font(theme::regular(12.0)).color(theme::TEXT_LIST));
                    }
                    if !user.email.is_empty() {
                        ui.label(egui::RichText::new(&user.email).font(theme::regular(12.0)).color(theme::MUTED));
                    }
                });
            });
            ui.add_space(10.0);
            if mri != state.me.mri {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    if widgets::primary_button(ui, "Chat", true).clicked() {
                        open_chat = true;
                        ui.close();
                    }
                });
                ui.add_space(10.0);
            }
        });
    if open_chat {
        let user = state.users.get(mri).cloned().unwrap_or(crate::model::User {
            mri: mri.to_owned(),
            display_name: state.name_of(mri),
            ..Default::default()
        });
        state.start_new_chat();
        state.pick_person(user);
    }
}
