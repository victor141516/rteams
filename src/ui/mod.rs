//! The window: the top bar, the app rail, the chat list and the open chat,
//! laid out as Teams' web client.

mod activity;
mod chat;
mod chatlist;
mod composer;
mod login;
pub mod message;
mod rail;
mod text;
mod topbar;
pub mod widgets;

use egui::{Align, Align2, CornerRadius, Layout, Rect, Ui, UiBuilder, pos2, vec2};

use crate::app::{App, AppAction};
use crate::state::{State, Status};
use crate::theme;

/// The top bar's height: the title bar, holding the search box.
pub const TOP_BAR: f32 = 48.0;
const RAIL: f32 = 72.0;
const LIST: f32 = 344.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, CornerRadius::ZERO, theme::APP_BG);
    let top = Rect::from_min_size(full.min, vec2(full.width(), TOP_BAR));
    // The top bar moves the window, as its title bar; before its own
    // controls, which keep their clicks.
    fastframe_titlebar::drag(ui, top);
    let mut actions = Vec::new();
    if let Some(login) = app.login.as_mut() {
        login::show(ui, login, full, &mut actions);
    } else if let Some(state) = app.state.as_mut() {
        let room = fastframe_titlebar::footprint(ui.ctx(), TOP_BAR);
        let bar = Rect::from_min_max(top.min, pos2(top.right() - room.right, top.bottom()));
        topbar::show(ui, state, bar, &mut actions);
        let rail_rect = Rect::from_min_max(pos2(full.left(), top.bottom()), pos2(full.left() + RAIL, full.bottom()));
        rail::show(ui, state, rail_rect);
        let body = Rect::from_min_max(pos2(rail_rect.right(), top.bottom()), full.max);
        match state.status.clone() {
            Status::Ready => workspace(ui, state, body),
            Status::Connecting => loading(ui, body),
            Status::Failed(error) => failed(ui, body, &error, &mut actions),
            Status::SignedOut(_) => {}
        }
        notice(ui, state, full);
    }
    window_controls(ui);
    let ctx = ui.ctx().clone();
    app.apply(actions, &ctx);
}

/// The chat list and the open chat.
fn workspace(ui: &mut Ui, state: &mut State, body: Rect) {
    let list = Rect::from_min_max(body.min, pos2(body.left() + LIST, body.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(list);
    match state.app {
        crate::state::App::Chat => chatlist::show(&mut child, state),
        crate::state::App::Activity => activity::show(&mut child, state),
    }

    let pane = Rect::from_min_max(pos2(list.right() + 2.0, body.top() + 4.0), body.max - vec2(8.0, 8.0));
    ui.painter().rect_filled(pane, CornerRadius::same(8), theme::PANE_BG);
    let mut child = ui.new_child(UiBuilder::new().max_rect(pane).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(pane);
    match state.current.clone() {
        _ if state.new_chat.is_some() => chat::show_new(&mut child, state),
        Some(id) if state.chat(&id).is_some() => chat::show(&mut child, state, &id),
        _ => {
            child.painter().text(
                pane.center(),
                Align2::CENTER_CENTER,
                "Pick a chat to start",
                theme::regular(16.0),
                theme::MUTED,
            );
        }
    }
}

fn loading(ui: &mut Ui, body: Rect) {
    let center = body.center();
    ui.put(Rect::from_center_size(center, vec2(32.0, 32.0)), egui::Spinner::new().size(32.0).color(theme::ACCENT));
    ui.painter().text(
        center + vec2(0.0, 40.0),
        Align2::CENTER_CENTER,
        "Loading your chats…",
        theme::regular(14.0),
        theme::MUTED,
    );
}

fn failed(ui: &mut Ui, body: Rect, error: &str, actions: &mut Vec<AppAction>) {
    let area = Rect::from_center_size(body.center(), vec2(420.0, 200.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Center)));
    child.label(egui::RichText::new("Couldn't connect to Teams").font(theme::bold(20.0)).color(theme::TEXT));
    child.add_space(8.0);
    child.label(egui::RichText::new(error).font(theme::regular(14.0)).color(theme::MUTED));
    child.add_space(16.0);
    if widgets::outline_button(&mut child, "Sign out").clicked() {
        actions.push(AppAction::SignOut);
    }
}

/// A failure, at the bottom of the window for a few seconds.
fn notice(ui: &mut Ui, state: &mut State, full: Rect) {
    let Some((text, since)) = state.notice.clone() else { return };
    let age = state.now() - since;
    if age > 6.0 {
        state.notice = None;
        return;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    let galley = ui.painter().layout(text, theme::regular(13.0), theme::TEXT, 520.0);
    let rect = Rect::from_center_size(
        pos2(full.center().x, full.bottom() - 48.0),
        galley.size() + vec2(32.0, 20.0),
    );
    egui::Area::new(egui::Id::unique("notice"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ui.ctx(), |ui| {
            ui.painter().rect_filled(rect, CornerRadius::same(6), theme::BUBBLE);
            ui.painter()
                .rect_stroke(rect, CornerRadius::same(6), egui::Stroke::new(1.0, theme::DIVIDER), egui::StrokeKind::Inside);
            ui.painter().galley(rect.min + vec2(16.0, 10.0), galley, theme::TEXT);
        });
}

/// The window's minimize, maximize and close buttons in the top bar, and
/// its resizable edges, while rteams draws the title bar (Windows and
/// Linux).
fn window_controls(ui: &mut Ui) {
    let style = fastframe_titlebar::Style {
        icon: theme::TEXT,
        button: theme::ROW_SELECTED,
        header_height: TOP_BAR,
    };
    fastframe_titlebar::controls(ui, &style, &fastframe_titlebar::Labels::default());
    fastframe_titlebar::resize(ui);
}
