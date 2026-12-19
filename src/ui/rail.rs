//! The app rail down the left edge: Chat, with the count of unread chats.

use egui::{CornerRadius, Rect, Sense, Ui, pos2, vec2};

use super::widgets;
use crate::state::State;
use crate::theme::{self, Icon};

pub fn show(ui: &mut Ui, state: &State, rect: Rect) {
    let center = pos2(rect.center().x, rect.top() + 28.0);
    let tile = Rect::from_center_size(center, vec2(48.0, 44.0));
    let response = ui.interact(tile, ui.scope_id().with("rail-chat"), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(tile, CornerRadius::same(4), theme::ROW_HOVER);
    }
    // The open app: Teams' filled icon in indigo, and a bar at the edge.
    ui.painter().rect_filled(
        Rect::from_center_size(pos2(rect.left() + 2.0, center.y), vec2(3.0, 20.0)),
        CornerRadius::same(2),
        theme::RAIL_SELECTED,
    );
    widgets::paint_icon(ui, Icon::ChatFilled, center, 24.0, theme::RAIL_SELECTED);
    let unread = state.unread_count();
    if unread > 0 {
        widgets::badge(ui, center + vec2(12.0, -10.0), unread);
    }
    widgets::named(response, "Chat").on_hover_text("Chat");
}
