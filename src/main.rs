#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! rteams: a fast, native client for Microsoft Teams (personal accounts) in
//! Rust and egui.

mod app;
mod auth;
mod backend;
mod html;
mod images;
mod model;
mod settings;
mod snapshot;
mod state;
mod teams;
mod theme;
mod ui;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("rteams=info,warn")).init();
    // The top bar is the title bar: on macOS under the hidden native one,
    // beside the traffic lights; elsewhere without a frame, unless chosen.
    fastframe_titlebar::init();
    fastframe_titlebar::set_enabled(!settings::load().system_title_bar);
    let macos = cfg!(target_os = "macos");
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("rteams")
        .with_app_id("rteams")
        .with_icon(theme::app_icon())
        .with_inner_size(snapshot::size().unwrap_or([1360.0, 880.0]))
        .with_min_inner_size([860.0, 560.0])
        .with_fullsize_content_view(macos)
        .with_titlebar_shown(!macos)
        .with_title_shown(!macos)
        .with_decorations(!fastframe_titlebar::enabled());
    if snapshot::enabled() {
        viewport = viewport.with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native("rteams", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
