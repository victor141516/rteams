//! The top bar: Teams' logo over the rail, the search box in the middle,
//! and your picture with its menu at the right.

use egui::{Align2, CornerRadius, Frame, Id, Key, Modifiers, Popup, PopupCloseBehavior, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use super::widgets;
use crate::app::AppAction;
use crate::state::State;
use crate::theme::{self, Icon};

pub fn show(ui: &mut Ui, state: &mut State, rect: Rect, actions: &mut Vec<AppAction>) {
    let y = rect.center().y;
    // Teams' mark over the rail.
    let logo = Rect::from_center_size(pos2(rect.left() + 34.0, y), vec2(24.0, 24.0));
    ui.painter().rect_filled(logo, CornerRadius::same(5), theme::ACCENT_STRONG);
    ui.painter()
        .text(logo.center(), Align2::CENTER_CENTER, "T", theme::bold(15.0), egui::Color32::WHITE);

    search(ui, state, rect);

    let me = state.me.clone();
    let avatar = Rect::from_center_size(pos2(rect.right() - 30.0, y), vec2(30.0, 30.0));
    let response = ui.interact(avatar, Id::unique("me-avatar"), Sense::click());
    widgets::paint_avatar(ui, avatar, state.picture(&me.mri).as_deref(), &me.mri, &me.display_name);
    widgets::presence_dot(ui, avatar.right_bottom() - vec2(4.0, 4.0), 5.0, theme::APP_BG);
    let response = widgets::named(response, "Your profile, app settings, and more")
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Your profile, app settings, and more");
    Popup::menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| me_menu(ui, state, actions));
}

fn search(ui: &mut Ui, state: &mut State, rect: Rect) {
    let id = Id::unique("top-search");
    if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::E)) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    let width = (rect.width() * 0.46).clamp(280.0, 720.0);
    let field = Rect::from_center_size(pos2(ui.max_rect().center().x, rect.center().y), vec2(width, 32.0));
    let focused = ui.memory(|memory| memory.has_focus(id));
    ui.painter().rect(
        field,
        CornerRadius::same(4),
        theme::SEARCH_BG,
        if focused { Stroke::new(1.0, theme::ACCENT) } else { Stroke::NONE },
        egui::StrokeKind::Inside,
    );
    widgets::paint_icon(ui, Icon::Search, pos2(field.left() + 38.0, field.center().y), 18.0, theme::MUTED);
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(
        pos2(field.left() + 56.0, field.top() + 6.0),
        pos2(field.right() - 12.0, field.bottom() - 4.0),
    )));
    let mut text = state.search.clone().unwrap_or_default();
    let response = child.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .frame(Frame::NONE)
            .hint_text(egui::RichText::new("Search").font(theme::regular(14.0)).color(theme::MUTED))
            .font(theme::regular(14.0))
            .text_color(theme::TEXT)
            .desired_width(f32::INFINITY),
    );
    if response.changed() {
        state.search = (!text.is_empty()).then_some(text);
    }
    if response.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
        state.search = None;
        response.surrender_focus();
    }
}

fn me_menu(ui: &mut Ui, state: &State, actions: &mut Vec<AppAction>) {
    ui.set_width(280.0);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        let me = &state.me;
        widgets::paint_avatar(ui, rect, state.picture(&me.mri).as_deref(), &me.mri, &me.display_name);
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.label(egui::RichText::new(&me.display_name).font(theme::semibold(15.0)).color(theme::TEXT));
            ui.label(egui::RichText::new(&me.email).font(theme::regular(12.0)).color(theme::MUTED));
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(12.0, 14.0), Sense::hover());
                widgets::presence_dot(ui, dot.center(), 5.0, theme::BUBBLE);
                ui.label(egui::RichText::new("Available").font(theme::regular(12.0)).color(theme::TEXT_LIST));
            });
        });
    });
    ui.add_space(8.0);
    widgets::hline(ui, theme::DIVIDER);
    ui.add_space(4.0);
    if !cfg!(target_os = "macos") {
        let system = !fastframe_titlebar::enabled();
        let label = if system { "Use rteams' title bar" } else { "Use the system title bar" };
        if widgets::menu_item(ui, Some(Icon::Settings), label, theme::TEXT).clicked() {
            actions.push(AppAction::SystemTitleBar(!system));
            ui.close();
        }
    }
    if widgets::menu_item(ui, Some(Icon::SignOut), "Sign out", theme::TEXT).clicked() {
        actions.push(AppAction::SignOut);
        ui.close();
    }
    ui.add_space(4.0);
}
