//! Small pieces shared by the views: avatars, icon buttons, pills, menus,
//! and Teams' way of writing times and days.

use chrono::{Datelike, Local, TimeZone};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    load::TexturePoll, pos2, vec2,
};

use crate::theme::{self, Icon};

/// A round picture, or the name's initials on a colour of its own while
/// the picture loads (or when it fails).
pub fn paint_avatar(ui: &Ui, rect: Rect, url: Option<&str>, key: &str, name: &str) {
    if let Some(url) = url {
        let image = egui::Image::new(url)
            .corner_radius(rect.width() / 2.0)
            .show_loading_spinner(false)
            .fit_to_exact_size(rect.size());
        if let Ok(TexturePoll::Ready { .. }) = image.load_for_size(ui.ctx(), rect.size()) {
            image.paint_at(ui, rect);
            return;
        }
    }
    ui.painter()
        .circle_filled(rect.center(), rect.width() / 2.0, theme::initial_color(key));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(name),
        theme::semibold(rect.height() * 0.38),
        Color32::WHITE,
    );
}

/// "Borja Rocha" → "BR", "ana" → "A".
pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace().filter(|w| w.chars().next().is_some_and(char::is_alphanumeric));
    let first = words.next().and_then(|w| w.chars().next());
    let last = words.next_back().and_then(|w| w.chars().next());
    [first, last].into_iter().flatten().flat_map(char::to_uppercase).collect()
}

/// The green dot of someone available, ringed in `ring` (the background).
pub fn presence_dot(ui: &Ui, center: Pos2, radius: f32, ring: Color32) {
    ui.painter().circle_filled(center, radius + 1.5, ring);
    ui.painter().circle_filled(center, radius, theme::PRESENCE);
    // Teams' check mark inside the dot.
    let s = radius * 0.5;
    let stroke = Stroke::new(1.2, ring);
    ui.painter().line_segment([center + vec2(-s, 0.0), center + vec2(-s * 0.2, s * 0.8)], stroke);
    ui.painter().line_segment([center + vec2(-s * 0.2, s * 0.8), center + vec2(s, -s * 0.7)], stroke);
}

/// The emoji the pickers offer.
const EMOJI: [&str; 40] = [
    "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🤣", "😊", "😇", "🙂", "😉", "😍", "🥰", "😘", "😋", "😜", "🤪", "😎", "🤩",
    "🥳", "😏", "😒", "😞", "😢", "😭", "😤", "😠", "😱", "🤔", "🤗", "🙄", "😴", "👍", "👎", "👏", "🙏", "❤️", "🔥", "🎉",
];

/// A grid of emoji; the one clicked.
pub fn emoji_grid(ui: &mut Ui, salt: &str) -> Option<&'static str> {
    let mut picked = None;
    ui.set_width(8.0 * 34.0);
    egui::Grid::new(("emoji-grid", salt)).spacing(vec2(2.0, 2.0)).show(ui, |ui| {
        for (index, emoji) in EMOJI.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_SELECTED);
            }
            ui.painter()
                .text(rect.center(), Align2::CENTER_CENTER, *emoji, theme::regular(20.0), theme::TEXT);
            if named(response, emoji).clicked() {
                picked = Some(*emoji);
                ui.close();
            }
            if index % 8 == 7 {
                ui.end_row();
            }
        }
    });
    picked
}

/// Teams' presence badge on a picture: a green check (available), red
/// (busy), red with a bar (do not disturb), yellow clock (away), or a grey
/// ring with a cross (offline).
pub fn presence_badge(ui: &Ui, center: Pos2, radius: f32, presence: crate::teams::api::Presence, ring: Color32) {
    use crate::teams::api::Presence;
    if presence == Presence::Available {
        presence_dot(ui, center, radius, ring);
        return;
    }
    let painter = ui.painter();
    painter.circle_filled(center, radius + 1.5, ring);
    match presence {
        Presence::Busy => {
            painter.circle_filled(center, radius, theme::BUSY);
        }
        Presence::DoNotDisturb => {
            painter.circle_filled(center, radius, theme::BUSY);
            painter.line_segment(
                [center - vec2(radius * 0.5, 0.0), center + vec2(radius * 0.5, 0.0)],
                Stroke::new(1.5, ring),
            );
        }
        Presence::Away => {
            painter.circle_filled(center, radius, theme::AWAY);
            let stroke = Stroke::new(1.2, ring);
            painter.line_segment([center, center + vec2(0.0, -radius * 0.55)], stroke);
            painter.line_segment([center, center + vec2(radius * 0.45, radius * 0.25)], stroke);
        }
        Presence::Offline | Presence::Available => {
            painter.circle_stroke(center, radius - 0.75, Stroke::new(1.2, theme::MUTED));
            let s = radius * 0.4;
            let stroke = Stroke::new(1.1, theme::MUTED);
            painter.line_segment([center + vec2(-s, -s), center + vec2(s, s)], stroke);
            painter.line_segment([center + vec2(-s, s), center + vec2(s, -s)], stroke);
        }
    }
}

/// Names a painted control for screen readers, as egui's own widgets are
/// named.
pub fn named(response: Response, label: &str) -> Response {
    let label = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    response
}

/// A square button showing `icon`, with Teams' hover tile and `label` as
/// its tooltip and accessible name.
pub fn icon_button(ui: &mut Ui, icon: Icon, icon_size: f32, size: f32, tint: Color32, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_icon_button(ui, rect, &response, icon, icon_size, tint);
    named(response, label)
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub fn paint_icon_button(ui: &Ui, rect: Rect, response: &Response, icon: Icon, icon_size: f32, tint: Color32) {
    let hovered = response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), Color32::from_white_alpha(14));
    }
    let tint = if hovered && tint != theme::ACCENT { theme::TEXT } else { tint };
    paint_icon(ui, icon, rect.center(), icon_size, tint);
}

pub fn paint_icon(ui: &Ui, icon: Icon, center: Pos2, size: f32, tint: Color32) {
    icon.image(tint, size)
        .paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
}

/// A red count, as the rail marks unread chats.
pub fn badge(ui: &Ui, center: Pos2, count: usize) {
    let label = if count > 99 { "99+".to_owned() } else { count.to_string() };
    let galley = ui.painter().layout_no_wrap(label, theme::semibold(10.0), Color32::WHITE);
    let width = (galley.size().x + 8.0).max(16.0);
    let rect = Rect::from_center_size(center, vec2(width, 16.0));
    ui.painter().rect_filled(rect, CornerRadius::same(8), theme::BADGE);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
}

/// A rounded filter chip ("Unread", "Meeting chats").
pub fn pill(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::regular(13.0), theme::TEXT);
    let size = vec2(galley.size().x + 18.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let (fill, stroke) = if selected {
        (theme::ACCENT_STRONG, Stroke::NONE)
    } else if response.hovered() {
        (theme::ROW_SELECTED, Stroke::new(1.0, theme::BORDER))
    } else {
        (Color32::TRANSPARENT, Stroke::new(1.0, theme::DIVIDER))
    };
    ui.painter()
        .rect(rect, CornerRadius::same(12), fill, stroke, StrokeKind::Inside);
    let color = if selected { Color32::WHITE } else { theme::TEXT_LIST };
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    named(response, text).on_hover_cursor(CursorIcon::PointingHand)
}

/// A filled button in Teams' indigo.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::semibold(14.0), Color32::WHITE);
    let size = vec2(galley.size().x + 32.0, 32.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if !enabled {
        theme::ACCENT_STRONG.gamma_multiply(0.45)
    } else if response.hovered() {
        Color32::from_rgb(0x4f, 0x52, 0xb2)
    } else {
        theme::ACCENT_STRONG
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    let response = named(response, text);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// An outlined button.
pub fn outline_button(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::semibold(14.0), theme::TEXT);
    let size = vec2(galley.size().x + 32.0, 32.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() { Color32::from_white_alpha(14) } else { Color32::TRANSPARENT };
    ui.painter()
        .rect(rect, CornerRadius::same(4), fill, Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
    named(response, text).on_hover_cursor(CursorIcon::PointingHand)
}

// --- Menus

/// A row of a Teams menu: an optional icon, the label, highlighted under
/// the pointer.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), 32.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_SELECTED);
    }
    let mut left = rect.left() + 12.0;
    if let Some(icon) = icon {
        paint_icon(ui, icon, pos2(left + 9.0, rect.center().y), 18.0, color);
        left += 30.0;
    }
    ui.painter().text(
        pos2(left, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::regular(14.0),
        color,
    );
    named(response, text).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn hline(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, color));
}

// --- Times

pub fn local(ms: i64) -> chrono::DateTime<Local> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Local::now)
}

/// "5:54 PM".
pub fn time_label(ms: i64) -> String {
    local(ms).format("%-I:%M %p").to_string()
}

/// The chat list's date: the time today, "Yesterday", the weekday this
/// week, "9/2" this year, "4/29/2025" before.
pub fn list_date(ms: i64) -> String {
    let when = local(ms);
    let today = Local::now().date_naive();
    let day = when.date_naive();
    let days = (today - day).num_days();
    if days == 0 {
        time_label(ms)
    } else if days == 1 {
        "Yesterday".into()
    } else if days < 7 {
        when.format("%A").to_string()
    } else if day.year() == today.year() {
        format!("{}/{}", day.month(), day.day())
    } else {
        format!("{}/{}/{}", day.month(), day.day(), day.year())
    }
}

/// The line between days in a chat: "Today 5:54 PM", "Yesterday 9:12
/// AM", "Friday, October 9 1:00 PM", "Sunday, August 5, 2018 8:38 AM".
pub fn separator_label(ms: i64) -> String {
    let when = local(ms);
    let today = Local::now().date_naive();
    let day = when.date_naive();
    let time = time_label(ms);
    match (today - day).num_days() {
        0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        _ if day.year() == today.year() => format!("{} {time}", when.format("%A, %B %-d")),
        _ => format!("{} {time}", when.format("%A, %B %-d, %Y")),
    }
}

/// The short time beside a call line: "12/9 2:08 PM".
pub fn short_stamp(ms: i64) -> String {
    let when = local(ms);
    format!("{}/{} {}", when.month(), when.day(), time_label(ms))
}

/// A reply quote's time: "12/19/2026 7:15 PM".
pub fn short_date_time(ms: i64) -> String {
    let when = local(ms);
    format!("{}/{}/{} {}", when.month(), when.day(), when.year(), time_label(ms))
}

pub fn same_day(a: i64, b: i64) -> bool {
    local(a).date_naive() == local(b).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_take_the_first_and_last_names() {
        assert_eq!(initials("Borja Rocha"), "BR");
        assert_eq!(initials("MONTSE BETETA"), "MB");
        assert_eq!(initials("ana"), "A");
        assert_eq!(initials("Victor de la Fuente"), "VF");
        assert_eq!(initials(""), "");
    }
}
