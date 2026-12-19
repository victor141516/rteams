//! The box to write in: "Type a message", growing with the text, Enter to
//! send and Shift+Enter for a new line, the bar above it while editing one
//! of your messages or answering one, images to send, and the `@` list of
//! the chat's people.

use egui::{Align2, CornerRadius, Frame, Id, Key, Modifiers, Rect, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::widgets;
use crate::html::Mention;
use crate::model::{Chat, ChatKind};
use crate::state::State;
use crate::theme::{self, Icon};

const LINE: f32 = 20.0;
const MAX_LINES: usize = 8;
const EDIT_BAR: f32 = 30.0;
const REPLY_BAR: f32 = 62.0;

fn editor_id(chat: &str) -> Id {
    Id::unique(("composer", chat))
}

/// The composer's height for the draft of `chat`.
pub fn height(ui: &Ui, state: &State, chat: &str, width: f32) -> f32 {
    let draft = state.drafts.get(chat).map(String::as_str).unwrap_or_default();
    let galley = ui.painter().layout(
        draft.to_owned(),
        theme::regular(14.0),
        theme::TEXT,
        (width - 110.0).max(80.0),
    );
    let lines = galley.rows.len().clamp(1, MAX_LINES);
    let editing = state.editing.as_ref().is_some_and(|(c, _)| c == chat);
    let bar = if editing {
        EDIT_BAR
    } else if state.replying.contains_key(chat) {
        REPLY_BAR
    } else {
        0.0
    };
    48.0 + (lines as f32 - 1.0) * LINE + bar
}

pub fn show(ui: &mut Ui, state: &mut State, chat: &Chat) {
    let area = ui.max_rect();
    let id = editor_id(&chat.id);
    let editing = state.editing.as_ref().is_some_and(|(c, _)| *c == chat.id);
    let mut rect = area;
    if editing {
        let bar = Rect::from_min_size(area.min, vec2(area.width(), EDIT_BAR));
        ui.painter().text(
            pos2(bar.left() + 12.0, bar.center().y),
            Align2::LEFT_CENTER,
            "Editing message",
            theme::semibold(12.0),
            theme::ACCENT,
        );
        let close = Rect::from_center_size(pos2(bar.right() - 16.0, bar.center().y), vec2(24.0, 24.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(close));
        if widgets::icon_button(&mut child, Icon::Dismiss, 16.0, 24.0, theme::MUTED, "Cancel editing").clicked()
            || ui.input(|input| input.key_pressed(Key::Escape))
        {
            state.cancel_edit();
        }
        rect.min.y += EDIT_BAR;
    } else if let Some(reply) = state.replying.get(&chat.id).cloned() {
        // The message being answered, as the quote it will carry.
        let bar = Rect::from_min_size(area.min, vec2(area.width(), REPLY_BAR - 6.0));
        ui.painter().rect_filled(bar, CornerRadius::same(4), theme::BUBBLE);
        ui.painter().rect_filled(
            Rect::from_min_size(bar.min + vec2(8.0, 8.0), vec2(3.0, bar.height() - 16.0)),
            CornerRadius::same(1),
            theme::QUOTE_BAR,
        );
        ui.painter().text(
            pos2(bar.left() + 20.0, bar.top() + 16.0),
            Align2::LEFT_CENTER,
            format!("{}  {}", reply.name, widgets::short_date_time(reply.time)),
            theme::regular(12.0),
            theme::TEXT_LIST,
        );
        let preview = super::chatlist::truncated(ui, &reply.preview, theme::regular(14.0), bar.width() - 64.0);
        ui.painter().text(
            pos2(bar.left() + 20.0, bar.top() + 37.0),
            Align2::LEFT_CENTER,
            preview,
            theme::regular(14.0),
            theme::TEXT,
        );
        let close = Rect::from_center_size(pos2(bar.right() - 16.0, bar.center().y), vec2(24.0, 24.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(close));
        if widgets::icon_button(&mut child, Icon::Dismiss, 16.0, 24.0, theme::MUTED, "Cancel reply").clicked()
            || ui.input(|input| input.key_pressed(Key::Escape))
        {
            state.replying.remove(&chat.id);
        }
        rect.min.y += REPLY_BAR;
    }
    if chat.disabled {
        ui.painter().rect_filled(rect, CornerRadius::same(4), theme::BUBBLE);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "You can't send messages because you are not a member of the chat.",
            theme::regular(13.0),
            theme::MUTED,
        );
        return;
    }

    let focused = ui.memory(|memory| memory.has_focus(id));
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        theme::PANE_BG,
        Stroke::new(1.0, if focused { theme::BORDER } else { theme::DIVIDER }),
        StrokeKind::Inside,
    );
    if focused {
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(rect.left() + 1.0, rect.bottom() - 2.0), pos2(rect.right() - 1.0, rect.bottom())),
            CornerRadius::same(1),
            theme::ACCENT,
        );
    }

    // The people a trailing `@word` could name, in group and meeting chats.
    let candidates = mention_candidates(state, chat);
    let mut mention = None;
    if focused && !candidates.is_empty() {
        let pick = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Tab) || input.consume_key(Modifiers::NONE, Key::Enter));
        if pick {
            mention = Some(candidates[0].clone());
        }
        let list = Rect::from_min_size(
            pos2(rect.left(), rect.top() - 6.0 - 40.0 * candidates.len() as f32),
            vec2(280.0, 40.0 * candidates.len() as f32),
        );
        egui::Area::new(Id::unique(("mentions", &chat.id)))
            .order(egui::Order::Foreground)
            .fixed_pos(list.min)
            .show(ui.ctx(), |ui| {
                ui.painter().rect(list, CornerRadius::same(6), theme::BUBBLE, Stroke::new(1.0, theme::DIVIDER), StrokeKind::Inside);
                for (index, user) in candidates.iter().enumerate() {
                    let row = Rect::from_min_size(list.min + vec2(0.0, 40.0 * index as f32), vec2(list.width(), 40.0));
                    let response = ui.interact(row, Id::unique(("mention", &chat.id, &user.mri)), egui::Sense::click());
                    if response.hovered() || index == 0 {
                        ui.painter().rect_filled(row.shrink(2.0), CornerRadius::same(4), theme::ROW_SELECTED);
                    }
                    let face = Rect::from_center_size(pos2(row.left() + 22.0, row.center().y), vec2(26.0, 26.0));
                    widgets::paint_avatar(ui, face, state.picture(&user.mri).as_deref(), &user.mri, &user.display_name);
                    ui.painter().text(
                        pos2(row.left() + 44.0, row.center().y),
                        Align2::LEFT_CENTER,
                        &user.display_name,
                        theme::regular(14.0),
                        theme::TEXT,
                    );
                    if widgets::named(response, &user.display_name).clicked() {
                        mention = Some(user.clone());
                    }
                }
            });
    }

    // An image pasted (Ctrl+V) goes out as it is.
    if focused && !starting_chat(chat) {
        let pasted: Vec<std::sync::Arc<egui::ColorImage>> = ui.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::PasteImage(image) => Some(image.clone()),
                    _ => None,
                })
                .collect()
        });
        for image in pasted {
            state.send_pasted_image(&chat.id, &image);
        }
    }

    // Enter sends; Shift+Enter breaks the line.
    let mut send = false;
    if focused {
        send = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp))
            && state.drafts.get(&chat.id).is_none_or(String::is_empty)
            && let Some(last) = state
                .histories
                .get(&chat.id)
                .and_then(|h| h.messages.iter().rev().find(|m| m.from == state.me.mri && m.is_bubble()))
                .map(|m| m.id.clone())
        {
            state.start_edit(&chat.id, &last);
        }
    }

    let send_center = pos2(rect.right() - 22.0, rect.bottom() - 24.0);
    let x = send_center.x - 44.0;
    ui.painter().vline(
        send_center.x - 22.0,
        (send_center.y - 10.0)..=(send_center.y + 10.0),
        Stroke::new(1.0, theme::DIVIDER),
    );
    let emoji = Rect::from_center_size(pos2(x, send_center.y), vec2(32.0, 32.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(emoji));
    let response = widgets::icon_button(&mut child, Icon::Emoji, 20.0, 32.0, theme::MUTED, "Emoji");
    emoji_popup(ui, state, chat, &response);
    let starting = starting_chat(chat);
    let x = if starting {
        x
    } else {
        let image = emoji.translate(vec2(-34.0, 0.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(image));
        if widgets::icon_button(&mut child, Icon::Image, 20.0, 32.0, theme::MUTED, "Send an image").clicked() {
            state.pick_images(ui.ctx(), &chat.id);
        }
        x - 34.0
    };

    let mut draft = state.drafts.get(&chat.id).cloned().unwrap_or_default();
    if let Some(user) = mention {
        // "@Bor" becomes "@Borja Rocha " and the message will name them.
        if let Some(at) = draft.rfind('@') {
            draft.truncate(at);
        }
        draft.push_str(&format!("@{} ", user.display_name));
        state.drafts.insert(chat.id.clone(), draft.clone());
        state.mentions.entry(chat.id.clone()).or_default().push(Mention {
            name: user.display_name.clone(),
            mri: user.mri.clone(),
        });
        let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = egui::text::CCursor::new(draft.chars().count());
        edit.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        edit.store(ui.ctx(), id);
    }
    let has_text = !draft.trim().is_empty();
    let send_rect = Rect::from_center_size(send_center, vec2(32.0, 32.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(send_rect));
    let tint = if has_text { theme::ACCENT } else { theme::MUTED };
    if widgets::icon_button(&mut child, Icon::Send, 20.0, 32.0, tint, "Send (Enter)").clicked() {
        send = true;
    }

    let text_rect = Rect::from_min_max(pos2(rect.left() + 14.0, rect.top() + 13.0), pos2(x - 20.0, rect.bottom() - 6.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(text_rect));
    let response = child.add(
        egui::TextEdit::multiline(&mut draft)
            .id(id)
            .frame(Frame::NONE)
            .hint_text(egui::RichText::new("Type a message").font(theme::regular(14.0)).color(theme::MUTED))
            .font(theme::regular(14.0))
            .text_color(theme::TEXT)
            .desired_rows(1)
            .desired_width(text_rect.width())
            .lock_focus(true),
    );
    if response.changed() {
        if draft.trim().is_empty() {
            state.drafts.remove(&chat.id);
        } else {
            state.drafts.insert(chat.id.clone(), draft.clone());
            if !starting {
                state.typed(&chat.id);
            }
        }
    }
    if send && !draft.trim().is_empty() {
        if starting {
            state.send_first(&draft);
        } else {
            state.send(&chat.id, &draft);
        }
        state.drafts.remove(&chat.id);
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    // Typing anywhere in the window writes here, as in Teams.
    if !ui.memory(|memory| memory.focused().is_some()) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
}

/// Whether `chat` is the one being started (it has no id yet).
fn starting_chat(chat: &Chat) -> bool {
    chat.id.starts_with("new:")
}

/// The people of a group or meeting chat whose name starts like the `@word`
/// the draft ends with.
fn mention_candidates(state: &State, chat: &Chat) -> Vec<crate::model::User> {
    if !matches!(chat.kind, ChatKind::Group | ChatKind::Meeting) {
        return Vec::new();
    }
    let draft = state.drafts.get(&chat.id).map(String::as_str).unwrap_or_default();
    let Some(at) = draft.rfind('@') else { return Vec::new() };
    let word = &draft[at + 1..];
    if word.contains('\n') || word.chars().count() > 30 || (at > 0 && !draft[..at].ends_with(char::is_whitespace)) {
        return Vec::new();
    }
    let word = word.to_lowercase();
    chat.members
        .iter()
        .filter(|mri| **mri != state.me.mri)
        .filter_map(|mri| state.users.get(mri))
        .filter(|user| {
            user.display_name
                .to_lowercase()
                .split_whitespace()
                .any(|part| part.starts_with(&word))
                || user.display_name.to_lowercase().starts_with(&word)
        })
        .take(6)
        .cloned()
        .collect()
}

/// A small grid of emoji to add to the draft.
fn emoji_popup(ui: &Ui, state: &mut State, chat: &Chat, anchor: &egui::Response) {
    let mut picked = None;
    egui::Popup::menu(anchor)
        .id(Id::unique(("emoji-popup", &chat.id)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_END)
        .show(|ui| picked = widgets::emoji_grid(ui, &chat.id));
    if let Some(emoji) = picked {
        state.drafts.entry(chat.id.clone()).or_default().push_str(emoji);
        ui.memory_mut(|memory| memory.request_focus(editor_id(&chat.id)));
    }
}
