//! The chat list: its header, the quick filters, and Favorites and Chats
//! with each chat's picture, name, newest message and date.

use egui::{Align2, Color32, CornerRadius, CursorIcon, Rect, ScrollArea, Sense, Ui, pos2, vec2};

use super::widgets;
use crate::model::{Chat, ChatKind};
use crate::state::{Filter, State};
use crate::theme::{self, Icon};

const ROW: f32 = 56.0;

pub fn show(ui: &mut Ui, state: &mut State) {
    let full = ui.max_rect();
    // The header: "Chat" and its buttons.
    let header = Rect::from_min_size(full.min, vec2(full.width(), 64.0));
    ui.painter().text(
        pos2(header.left() + 36.0, header.center().y),
        Align2::LEFT_CENTER,
        "Chat",
        theme::bold(20.0),
        theme::TEXT,
    );
    let rect = Rect::from_center_size(pos2(header.right() - 36.0, header.center().y), vec2(32.0, 32.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if widgets::icon_button(&mut child, Icon::Search, 20.0, 32.0, theme::MUTED, "Search chats (Ctrl+E)").clicked() {
        ui.memory_mut(|memory| memory.request_focus(egui::Id::unique("top-search")));
    }
    ui.allocate_rect(header, Sense::hover());

    // The quick filters.
    ui.horizontal(|ui| {
        ui.add_space(36.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        for (filter, label) in [(Filter::Unread, "Unread"), (Filter::Meetings, "Meeting chats"), (Filter::Unmuted, "Unmuted")] {
            let selected = state.filter == Some(filter);
            if widgets::pill(ui, label, selected).clicked() {
                state.filter = if selected { None } else { Some(filter) };
            }
        }
    });
    ui.add_space(10.0);

    let chats: Vec<Chat> = state.sorted_chats().into_iter().cloned().collect();
    let favorites: Vec<&Chat> = chats.iter().filter(|chat| chat.favorite).collect();
    let others: Vec<&Chat> = chats.iter().filter(|chat| !chat.favorite).collect();
    let mut open = None;
    ScrollArea::vertical()
        .id_salt("chat-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !favorites.is_empty() {
                if section(ui, "Favorites", state.favorites_open) {
                    state.favorites_open = !state.favorites_open;
                }
                if state.favorites_open {
                    for chat in &favorites {
                        if row(ui, state, chat) {
                            open = Some(chat.id.clone());
                        }
                    }
                }
            }
            if section(ui, "Chats", state.chats_open) {
                state.chats_open = !state.chats_open;
            }
            if state.chats_open {
                for chat in &others {
                    if row(ui, state, chat) {
                        open = Some(chat.id.clone());
                    }
                }
            }
            if chats.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    let text = if state.filter.is_some() || state.search.is_some() { "No chats match" } else { "No chats yet" };
                    ui.label(egui::RichText::new(text).font(theme::regular(13.0)).color(theme::MUTED));
                });
            }
            ui.add_space(12.0);
        });
    if let Some(id) = open {
        state.open(&id);
    }
}

/// A folder's heading; `true` when clicked (to fold or unfold it).
fn section(ui: &mut Ui, title: &str, open: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let icon = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    let color = if response.hovered() { theme::TEXT } else { theme::TEXT_LIST };
    widgets::paint_icon(ui, icon, pos2(rect.left() + 25.0, rect.center().y), 12.0, color);
    ui.painter().text(
        pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        theme::regular(14.0),
        color,
    );
    widgets::named(response, title).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// One chat; `true` when clicked.
fn row(ui: &mut Ui, state: &State, chat: &Chat) -> bool {
    let width = ui.available_width();
    let (outer, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    let rect = Rect::from_min_max(pos2(outer.left() + 18.0, outer.top()), pos2(outer.right() - 14.0, outer.bottom()));
    let selected = state.current.as_deref() == Some(chat.id.as_str());
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_SELECTED);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_HOVER);
    }
    let avatar = Rect::from_center_size(pos2(rect.left() + 37.0, rect.center().y), vec2(36.0, 36.0));
    chat_avatar(ui, state, chat, avatar, if selected { theme::ROW_SELECTED } else { theme::APP_BG });

    let unread = !chat.read;
    let title = state.title(chat);
    let left = rect.left() + 70.0;
    let right = rect.right() - 36.0;
    let date = chat.last.as_ref().map(|last| widgets::list_date(last.time)).unwrap_or_default();
    let date_galley = ui.painter().layout_no_wrap(
        date,
        if unread { theme::semibold(12.0) } else { theme::regular(12.0) },
        if unread { theme::TEXT } else { theme::MUTED },
    );
    let date_width = date_galley.size().x;
    let preview = preview_line(state, chat);
    let name_y = if preview.is_empty() { rect.center().y } else { rect.center().y - 9.0 };
    let name_color = if unread { theme::TEXT } else { theme::TEXT_LIST };
    let name_font = if unread { theme::bold(14.0) } else { theme::regular(14.0) };
    let name = truncated(ui, &title, name_font.clone(), right - left - date_width - 8.0);
    ui.painter().text(pos2(left, name_y), Align2::LEFT_CENTER, name, name_font, name_color);
    ui.painter().galley(
        pos2(right - date_width, name_y - date_galley.size().y / 2.0),
        date_galley,
        theme::MUTED,
    );
    if !preview.is_empty() {
        let font = if unread { theme::semibold(12.0) } else { theme::regular(12.0) };
        let text = truncated(ui, &preview, font.clone(), right - left);
        ui.painter().text(
            pos2(left, rect.center().y + 9.0),
            Align2::LEFT_CENTER,
            text,
            font,
            if unread { theme::TEXT } else { theme::MUTED },
        );
    }
    if unread {
        ui.painter().circle_filled(pos2(rect.right() - 18.0, name_y), 3.5, theme::TEXT);
    }
    widgets::named(response, &title).clicked()
}

/// "MONTSE: lpa", "You: hello", or the text alone in a one-on-one chat.
fn preview_line(state: &State, chat: &Chat) -> String {
    let Some(last) = &chat.last else { return String::new() };
    if last.text.is_empty() {
        return String::new();
    }
    if last.from == state.me.mri {
        return format!("You: {}", last.text);
    }
    match chat.kind {
        ChatKind::OneOnOne | ChatKind::Notes => last.text.clone(),
        _ => {
            let name = if last.name.is_empty() { state.name_of(&last.from) } else { last.name.clone() };
            let first = name.split_whitespace().next().unwrap_or(&name).to_owned();
            format!("{first}: {}", last.text)
        }
    }
}

/// The picture of a chat: the person's, a calendar for meetings, two
/// people for groups.
pub fn chat_avatar(ui: &Ui, state: &State, chat: &Chat, rect: Rect, ring: Color32) {
    match chat.kind {
        ChatKind::Meeting => {
            ui.painter().circle_filled(rect.center(), rect.width() / 2.0, theme::MEETING_TILE);
            widgets::paint_icon(ui, Icon::CalendarSmall, rect.center(), rect.width() * 0.5, theme::ACCENT);
        }
        ChatKind::Group => {
            let people: Vec<&str> = chat.others(&state.me.mri).take(2).collect();
            let small = rect.width() * 0.66;
            for (index, mri) in people.iter().enumerate().rev() {
                let offset = if index == 0 { vec2(-1.0, -1.0) } else { vec2(1.0, 1.0) } * (rect.width() - small) / 2.0;
                let r = Rect::from_center_size(rect.center() + offset, vec2(small, small));
                ui.painter().circle_filled(r.center(), small / 2.0 + 1.5, ring);
                let name = state.name_of(mri);
                widgets::paint_avatar(ui, r, state.picture(mri).as_deref(), mri, &name);
            }
        }
        ChatKind::OneOnOne | ChatKind::Notes => {
            let mri = state.peer(chat).unwrap_or_default();
            let name = state.name_of(&mri);
            widgets::paint_avatar(ui, rect, state.picture(&mri).as_deref(), &mri, &name);
            if chat.kind == ChatKind::Notes {
                widgets::presence_dot(ui, rect.right_bottom() - vec2(5.0, 5.0), 5.0, ring);
            }
        }
    }
}

/// `text` cut with an ellipsis to fit `width`.
pub fn truncated(ui: &Ui, text: &str, font: egui::FontId, width: f32) -> String {
    let fits = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x <= width;
    if fits(text) {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if fits(&candidate) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    chars[..low].iter().collect::<String>().trim_end().to_owned() + "…"
}
