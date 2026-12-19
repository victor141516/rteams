//! The app rail down the left edge: Activity, and Chat with the count of
//! unread chats.

use egui::{CornerRadius, Rect, Sense, Ui, pos2, vec2};

use super::widgets;
use crate::state::{App, State};
use crate::theme::{self, Icon};

pub fn show(ui: &mut Ui, state: &mut State, rect: Rect) {
    let activity = item(
        ui,
        pos2(rect.center().x, rect.top() + 28.0),
        rect.left(),
        state.app == App::Activity,
        (Icon::ActivityFilled, Icon::Activity),
        "Activity",
        0,
    );
    if activity {
        state.open_activity();
    }
    let unread = state.unread_count();
    let chat = item(
        ui,
        pos2(rect.center().x, rect.top() + 84.0),
        rect.left(),
        state.app == App::Chat,
        (Icon::ChatFilled, Icon::ChatOutline),
        "Chat",
        unread,
    );
    if chat {
        state.app = App::Chat;
    }
}

/// One app: its icon (filled in indigo with a bar at the edge while open),
/// its name under it, and a count; `true` when clicked.
fn item(ui: &mut Ui, center: egui::Pos2, edge: f32, open: bool, icons: (Icon, Icon), name: &str, count: usize) -> bool {
    let tile = Rect::from_center_size(center + vec2(0.0, 6.0), vec2(56.0, 52.0));
    let response = ui.interact(tile, ui.scope_id().with(("rail", name)), Sense::click());
    if response.hovered() && !open {
        ui.painter().rect_filled(tile, CornerRadius::same(4), theme::ROW_HOVER);
    }
    let color = if open { theme::RAIL_SELECTED } else { theme::MUTED };
    if open {
        ui.painter().rect_filled(
            Rect::from_center_size(pos2(edge + 2.0, tile.center().y), vec2(3.0, 20.0)),
            CornerRadius::same(2),
            theme::RAIL_SELECTED,
        );
    }
    widgets::paint_icon(ui, if open { icons.0 } else { icons.1 }, center, 24.0, color);
    ui.painter().text(
        pos2(center.x, center.y + 23.0),
        egui::Align2::CENTER_CENTER,
        name,
        if open { theme::semibold(10.0) } else { theme::regular(10.0) },
        color,
    );
    if count > 0 {
        widgets::badge(ui, center + vec2(12.0, -10.0), count);
    }
    widgets::named(response, name).clicked()
}
