//! Signing in with a personal account or a work or school one: a code to
//! type at Microsoft's page, the page opened in the browser, and rteams
//! waiting for the approval.

use egui::{Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Ui, UiBuilder, vec2};

use super::widgets;
use crate::app::{AppAction, Login};
use crate::auth::Kind;
use crate::theme;

pub fn show(ui: &mut Ui, login: &mut Login, full: Rect, actions: &mut Vec<AppAction>) {
    let card = Rect::from_center_size(full.center(), vec2(440.0, 430.0));
    ui.painter().rect_filled(card, CornerRadius::same(8), theme::PANE_BG);
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(card.shrink2(vec2(40.0, 36.0)))
            .layout(Layout::top_down(Align::Center)),
    );
    let ui = &mut child;
    let (logo, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
    ui.painter().rect_filled(logo, CornerRadius::same(10), theme::ACCENT_STRONG);
    ui.painter()
        .text(logo.center(), Align2::CENTER_CENTER, "T", theme::bold(28.0), egui::Color32::WHITE);
    ui.add_space(18.0);
    ui.label(RichText::new("Microsoft Teams").font(theme::bold(22.0)).color(theme::TEXT));
    ui.add_space(6.0);
    ui.label(
        RichText::new("Sign in with your Microsoft account")
            .font(theme::regular(14.0))
            .color(theme::TEXT_LIST),
    );
    ui.add_space(26.0);

    match (&login.waiting, &login.code) {
        (Some(_), Some(code)) => {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    if login.opened { "In the page that opened," } else { "Go to" },
                    if login.opened { "enter this code:" } else { "the sign-in page and enter:" }
                ))
                .font(theme::regular(14.0))
                .color(theme::TEXT_LIST),
            );
            ui.add_space(10.0);
            ui.label(RichText::new(&code.user_code).font(theme::mono(30.0)).color(theme::TEXT));
            ui.add_space(14.0);
            let uri = code.verification_uri.clone();
            let user_code = code.user_code.clone();
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 260.0).max(0.0) / 2.0);
                if widgets::primary_button(ui, "Open the page", true).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&uri));
                    login.opened = true;
                }
                if widgets::outline_button(ui, "Copy code").clicked() {
                    ui.ctx().copy_text(user_code);
                }
            });
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 210.0).max(0.0) / 2.0);
                ui.add(egui::Spinner::new().size(14.0).color(theme::ACCENT));
                ui.label(
                    RichText::new("Waiting for you to approve…")
                        .font(theme::regular(13.0))
                        .color(theme::MUTED),
                );
            });
        }
        (Some(_), None) => {
            ui.add(egui::Spinner::new().size(24.0).color(theme::ACCENT));
        }
        (None, _) => {
            if widgets::primary_button(ui, "Sign in with a personal account", true).clicked() {
                actions.push(AppAction::StartSignIn(Kind::Personal));
            }
            ui.add_space(10.0);
            if widgets::outline_button(ui, "Sign in with a work or school account").clicked() {
                actions.push(AppAction::StartSignIn(Kind::Work));
            }
            ui.add_space(14.0);
            ui.label(
                RichText::new("rteams opens Microsoft's sign-in page in your browser.")
                    .font(theme::regular(12.0))
                    .color(theme::MUTED),
            );
        }
    }
    if let Some(error) = &login.error {
        ui.add_space(16.0);
        ui.label(RichText::new(error).font(theme::regular(13.0)).color(theme::DANGER));
    }
}
