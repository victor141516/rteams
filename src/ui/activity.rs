//! The Activity feed in place of the chat list: who reacted, mentioned you
//! or wrote, newest first; clicking an entry opens its chat.

use egui::{Align2, CornerRadius, Rect, ScrollArea, Sense, Ui, pos2, vec2};

use super::{chatlist, widgets};
use crate::state::State;
use crate::theme;

const ROW: f32 = 72.0;

pub fn show(ui: &mut Ui, state: &mut State) {
    let full = ui.max_rect();
    let header = Rect::from_min_size(full.min, vec2(full.width(), 64.0));
    ui.painter().text(
        pos2(header.left() + 36.0, header.center().y),
        Align2::LEFT_CENTER,
        "Activity",
        theme::bold(20.0),
        theme::TEXT,
    );
    ui.allocate_rect(header, Sense::hover());
    if !state.activity_loaded {
        ui.put(
            Rect::from_center_size(pos2(full.center().x, header.bottom() + 60.0), vec2(24.0, 24.0)),
            egui::Spinner::new().size(24.0).color(theme::ACCENT),
        );
        return;
    }
    if state.activity.is_empty() {
        let mut job = egui::text::LayoutJob::simple(
            "You will see @mentions, reactions and other notifications here.".to_owned(),
            theme::regular(14.0),
            theme::TEXT_LIST,
            full.width() - 72.0,
        );
        job.halign = egui::Align::Center;
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter()
            .galley(pos2(full.center().x, header.bottom() + 80.0), galley, theme::TEXT_LIST);
        return;
    }
    let mut open = None;
    ScrollArea::vertical().id_salt("activity").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for item in &state.activity {
            let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            let rect = Rect::from_min_max(pos2(outer.left() + 18.0, outer.top()), pos2(outer.right() - 14.0, outer.bottom()));
            if response.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_HOVER);
            }
            let name = match state.users.get(&item.from) {
                Some(user) => user.display_name.clone(),
                None if !item.name.is_empty() => item.name.clone(),
                None => state.name_of(&item.from),
            };
            let avatar = Rect::from_center_size(pos2(rect.left() + 37.0, rect.center().y), vec2(36.0, 36.0));
            widgets::paint_avatar(ui, avatar, state.picture(&item.from).as_deref(), &item.from, &name);
            let left = rect.left() + 70.0;
            let right = rect.right() - 12.0;
            let date = ui.painter().text(
                pos2(right, rect.center().y - 16.0),
                Align2::RIGHT_CENTER,
                widgets::list_date(item.time),
                theme::regular(12.0),
                theme::MUTED,
            );
            let title = chatlist::truncated(ui, &name, theme::semibold(14.0), date.left() - left - 8.0);
            ui.painter()
                .text(pos2(left, rect.center().y - 16.0), Align2::LEFT_CENTER, title, theme::semibold(14.0), theme::TEXT);
            let place = state.chat(&item.chat).map(|chat| state.title(chat)).unwrap_or_default();
            let place = chatlist::truncated(ui, &place, theme::regular(12.0), right - left);
            ui.painter()
                .text(pos2(left, rect.center().y + 2.0), Align2::LEFT_CENTER, place, theme::regular(12.0), theme::MUTED);
            let text = chatlist::truncated(ui, &item.text, theme::regular(12.0), right - left);
            ui.painter()
                .text(pos2(left, rect.center().y + 19.0), Align2::LEFT_CENTER, text, theme::regular(12.0), theme::TEXT_LIST);
            if widgets::named(response, &name).clicked() {
                open = Some(item.chat.clone());
            }
        }
    });
    if let Some(chat) = open {
        state.open(&chat);
    }
}
