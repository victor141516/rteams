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

fn header(ui: &mut Ui, state: &mut State, chat: &crate::model::Chat, rect: Rect) {
    let y = rect.center().y;
    let avatar = Rect::from_center_size(pos2(rect.left() + 38.0, y), vec2(32.0, 32.0));
    chatlist::chat_avatar(ui, state, chat, avatar, theme::PANE_BG);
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

    // Who is in a group or meeting chat.
    if chat.kind == ChatKind::Meeting || chat.kind == ChatKind::Group {
        let mut people: Vec<String> = chat.members.iter().map(|mri| state.name_of(mri)).collect();
        if !chat.members.contains(&state.me.mri) {
            people.push(state.me.display_name.clone());
        }
        let count = people.len();
        let r = Rect::from_center_size(pos2(rect.right() - 40.0, y), vec2(48.0, 32.0));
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
    let messages: Vec<Message> = history.messages.clone();
    let has_older = history.older.is_some();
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
                intro(ui, state, chat);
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

/// The top of a one-on-one chat's history: "Now chatting with …".
fn intro(ui: &mut Ui, state: &State, chat: &crate::model::Chat) {
    if chat.kind != ChatKind::OneOnOne {
        return;
    }
    let Some(mri) = state.peer(chat) else { return };
    let name = state.name_of(&mri);
    let first = name.split_whitespace().next().unwrap_or(&name).to_owned();
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        let (rect, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
        widgets::paint_avatar(ui, rect, state.picture(&mri).as_deref(), &mri, &name);
        ui.add_space(14.0);
        ui.label(
            egui::RichText::new(format!("Now chatting with {first}"))
                .font(theme::semibold(20.0))
                .color(theme::TEXT),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(format!("{name} is in your contacts"))
                .font(theme::regular(14.0))
                .color(theme::TEXT_LIST),
        );
        ui.add_space(24.0);
    });
}
