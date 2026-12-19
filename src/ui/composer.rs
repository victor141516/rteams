//! The box to write in: "Type a message", growing with the text, Enter to
//! send and Shift+Enter for a new line, and the bar above it while editing
//! one of your messages.

use egui::{Align2, CornerRadius, Frame, Id, Key, Modifiers, Rect, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::widgets;
use crate::model::Chat;
use crate::state::State;
use crate::theme::{self, Icon};

const LINE: f32 = 20.0;
const MAX_LINES: usize = 8;
const EDIT_BAR: f32 = 30.0;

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
    48.0 + (lines as f32 - 1.0) * LINE + if editing { EDIT_BAR } else { 0.0 }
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

    let mut draft = state.drafts.get(&chat.id).cloned().unwrap_or_default();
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
            state.typed(&chat.id);
        }
    }
    if send && !draft.trim().is_empty() {
        state.send(&chat.id, &draft);
        state.drafts.remove(&chat.id);
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    // Typing anywhere in the window writes here, as in Teams.
    if !ui.memory(|memory| memory.focused().is_some()) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
}

/// A small grid of emoji to add to the draft.
fn emoji_popup(ui: &Ui, state: &mut State, chat: &Chat, anchor: &egui::Response) {
    const EMOJI: [&str; 40] = [
        "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🤣", "😊", "😇", "🙂", "😉", "😍", "🥰", "😘", "😋", "😜", "🤪", "😎",
        "🤩", "🥳", "😏", "😒", "😞", "😢", "😭", "😤", "😠", "😱", "🤔", "🤗", "🙄", "😴", "👍", "👎", "👏", "🙏", "❤️",
        "🔥", "🎉",
    ];
    let mut picked = None;
    egui::Popup::menu(anchor)
        .id(Id::unique(("emoji-popup", &chat.id)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_END)
        .show(|ui| {
            ui.set_width(8.0 * 34.0);
            egui::Grid::new(("emoji-grid", &chat.id)).spacing(vec2(2.0, 2.0)).show(ui, |ui| {
                for (index, emoji) in EMOJI.iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
                    if response.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_SELECTED);
                    }
                    ui.painter()
                        .text(rect.center(), Align2::CENTER_CENTER, *emoji, theme::regular(20.0), theme::TEXT);
                    if widgets::named(response, emoji).clicked() {
                        picked = Some(*emoji);
                    }
                    if index % 8 == 7 {
                        ui.end_row();
                    }
                }
            });
        });
    if let Some(emoji) = picked {
        state.drafts.entry(chat.id.clone()).or_default().push_str(emoji);
        ui.memory_mut(|memory| memory.request_focus(editor_id(&chat.id)));
    }
}
