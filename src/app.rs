//! The process shell: signing in, the signed-in account's state, and the
//! window's title.

use std::sync::mpsc;

use crate::auth::{self, DeviceCode};
use crate::backend::{self, SignIn};
use crate::images::RemoteImages;
use crate::state::{State, Status};
use crate::theme;

/// The sign-in screen's state.
#[derive(Default)]
pub struct Login {
    pub code: Option<DeviceCode>,
    pub error: Option<String>,
    /// Waiting for Microsoft: the code, then the approval.
    pub waiting: Option<mpsc::Receiver<SignIn>>,
    /// Whether the code's page was opened in the browser already.
    pub opened: bool,
}

pub enum AppAction {
    /// Signs in with a personal account, or a work or school one.
    StartSignIn(auth::Kind),
    SignOut,
    /// The desktop's window frame (`true`) or rteams' top bar as the title
    /// bar, saved for the next launches.
    SystemTitleBar(bool),
}

pub struct App {
    pub state: Option<State>,
    pub login: Option<Login>,
    pub images: RemoteImages,
    runtime: tokio::runtime::Runtime,
    title: String,
    snapshot: Option<crate::snapshot::Snapshot>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rteams-io")
            .enable_all()
            .build()
            .expect("tokio runtime");
        let images = RemoteImages::new(runtime.handle().clone());
        theme::install(&cc.egui_ctx, &images);
        let mut app = Self {
            state: None,
            login: None,
            images,
            runtime,
            title: String::new(),
            snapshot: crate::snapshot::Snapshot::from_env(),
        };
        match auth::load() {
            Some(account) => app.state = Some(State::new(account, app.runtime.handle(), &cc.egui_ctx)),
            None => app.login = Some(Login::default()),
        }
        app
    }

    pub fn apply(&mut self, actions: Vec<AppAction>, ctx: &egui::Context) {
        for action in actions {
            match action {
                AppAction::StartSignIn(kind) => {
                    let login = self.login.get_or_insert_with(Login::default);
                    login.error = None;
                    login.code = None;
                    login.opened = false;
                    login.waiting = Some(backend::start_sign_in(self.runtime.handle(), ctx.clone(), kind));
                }
                AppAction::SignOut => {
                    if let Err(error) = auth::remove() {
                        log::warn!("removing the account: {error:#}");
                    }
                    self.state = None;
                    self.login = Some(Login::default());
                }
                AppAction::SystemTitleBar(on) => {
                    fastframe_titlebar::set_enabled(!on);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(on));
                    let mut settings = crate::settings::load();
                    settings.system_title_bar = on;
                    if let Err(error) = crate::settings::save(&settings) {
                        log::error!("saving settings: {error:#}");
                    }
                }
            }
        }
    }

    fn poll_login(&mut self, ctx: &egui::Context) {
        let Some(login) = self.login.as_mut() else { return };
        let Some(receiver) = &login.waiting else { return };
        while let Ok(step) = receiver.try_recv() {
            match step {
                SignIn::Code(code) => {
                    if !crate::snapshot::enabled() && open::that_detached(&code.verification_uri).is_ok() {
                        login.opened = true;
                    }
                    login.code = Some(code);
                }
                SignIn::Done(account) => {
                    if let Err(error) = auth::save(&account) {
                        log::error!("saving the account: {error:#}");
                    }
                    self.login = None;
                    self.state = Some(State::new(account, self.runtime.handle(), ctx));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    return;
                }
                SignIn::Failed(error) => {
                    login.error = Some(error);
                    login.waiting = None;
                    login.code = None;
                    return;
                }
            }
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match &self.state {
            Some(state) if state.status == Status::Ready => {
                let unread = state.unread_count();
                let place = state
                    .current
                    .as_deref()
                    .and_then(|id| state.chat(id))
                    .map(|chat| state.title(chat))
                    .unwrap_or_default();
                let prefix = if unread > 0 { format!("({unread}) ") } else { String::new() };
                if place.is_empty() {
                    format!("{prefix}Chat | rteams")
                } else {
                    format!("{prefix}{place} | rteams")
                }
            }
            _ => "rteams".to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(state) = self.state.as_mut() {
            state.poll(ctx, &self.images);
            if let Status::SignedOut(reason) = &state.status {
                log::warn!("signed out: {reason}");
                let reason = reason.clone();
                self.state = None;
                self.login = Some(Login {
                    error: Some(format!("Sign in again ({reason})")),
                    ..Login::default()
                });
            }
        }
        self.poll_login(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::ui::show(self, ui);
        fastframe_titlebar::window_menu(frame, ui.ctx());
        fastframe_titlebar::align_traffic_lights(frame, ui.ctx(), crate::ui::TOP_BAR);
        let ctx = ui.ctx().clone();
        self.update_title(&ctx);
        if let Some(mut snapshot) = self.snapshot.take() {
            snapshot.tick(self, &ctx);
            self.snapshot = Some(snapshot);
        }
    }
}
