//! The network side of the interface: commands go in, events come out, and
//! every call runs on the tokio runtime so the window never waits on it.

use std::collections::HashSet;
use std::sync::mpsc;

use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::auth::{self, Account, SignedOut};
use crate::model::{Activity, Chat, Message, User};
use crate::teams::api::{Client, Outgoing, Presence};
use crate::teams::trouter::{self, Push};

#[derive(Debug)]
pub enum Command {
    /// The chat list again (after a reconnection, say).
    Chats,
    /// A chat's newest messages, or the page `older` links to.
    Messages { chat: String, older: Option<String> },
    Send { chat: String, outgoing: Outgoing, client_id: String },
    /// Uploads an image and sends it (with `outgoing`'s text after it).
    SendImage { chat: String, outgoing: Outgoing, client_id: String, image: Image },
    /// Starts a chat with someone and sends it its first message.
    StartChat { mri: String, outgoing: Outgoing, client_id: String },
    Edit { chat: String, id: String, html: String },
    Delete { chat: String, id: String },
    React { chat: String, id: String, key: String, add: bool },
    MarkRead { chat: String, id: String, client_id: String },
    Typing { chat: String },
    /// Profiles of people not met yet.
    Users(Vec<String>),
    Favorite { chat: String, add: bool },
    Mute { chat: String, muted: bool },
    /// Hides the chat (and its history) until its next message.
    Hide { chat: String, at: i64 },
    /// Marks the chat unread from that message on, or (`None`) clears
    /// that mark.
    Bookmark { chat: String, from: Option<(String, String)> },
    SearchUsers(String),
    Presence(Vec<String>),
    Activity,
}

/// An image to send.
#[derive(Debug)]
pub struct Image {
    pub name: String,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub enum Event {
    /// Signed in: who you are and your chats.
    Ready { me: User, chats: Vec<Chat>, favorites: Vec<String> },
    Chats { chats: Vec<Chat>, favorites: Vec<String> },
    Messages { chat: String, messages: Vec<Message>, older: Option<String>, was_older: bool },
    MessagesFailed { chat: String, error: String },
    /// A message arrived or changed.
    Message { chat: String, message: Message, update: bool },
    /// A chat's read mark moved (here or on another device).
    Horizon { chat: String, horizon: i64 },
    Typing { chat: String, from: String, name: String },
    Sent { chat: String, client_id: String, id: String },
    SendFailed { chat: String, client_id: String, error: String },
    /// The chat started with `mri` for a first message.
    ChatStarted { mri: String, chat: String, client_id: String, id: String },
    Users(Vec<User>),
    SearchResults { query: String, users: Vec<User> },
    Presence(Vec<(String, Presence)>),
    Activity(Vec<Activity>),
    /// A new entry of the Activity feed, live.
    ActivityItem(Activity),
    /// What pictures load with, renewed before it expires.
    ImageAuth(crate::images::ImageAuth),
    /// The push socket is up (`true`) or reconnecting.
    Live(bool),
    /// The refresh token was rotated: save it.
    Account(Account),
    /// The account must sign in again.
    SignedOut(String),
    Error(String),
}

pub struct Backend {
    pub commands: UnboundedSender<Command>,
    pub events: mpsc::Receiver<Event>,
}

impl Backend {
    pub fn start(account: Account, runtime: &tokio::runtime::Handle, ctx: egui::Context) -> Self {
        let (commands, receiver) = unbounded_channel();
        let (sender, events) = mpsc::channel();
        let emit = Emit { sender, ctx };
        runtime.spawn(run(Client::new(account), receiver, emit));
        Self { commands, events }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

#[derive(Clone)]
struct Emit {
    sender: mpsc::Sender<Event>,
    ctx: egui::Context,
}

impl Emit {
    fn send(&self, event: Event) {
        let _ = self.sender.send(event);
        self.ctx.request_repaint();
    }

    /// Reports a failed call, or the end of the session when the refresh
    /// token stopped working.
    fn error(&self, what: &str, error: &anyhow::Error) {
        if let Some(signed_out) = error.downcast_ref::<SignedOut>() {
            self.send(Event::SignedOut(signed_out.0.clone()));
        } else {
            log::warn!("{what}: {error:#}");
            self.send(Event::Error(format!("{what}: {error}")));
        }
    }
}

async fn run(client: Client, mut commands: UnboundedReceiver<Command>, emit: Emit) {
    let me = match start(&client).await {
        Ok((me, chats, favorites)) => {
            emit.send(Event::Ready { me: me.clone(), chats, favorites });
            me
        }
        Err(error) => {
            emit.error("signing in", &error);
            return;
        }
    };
    let mut saved = client.account().await.refresh_token;
    emit.send(Event::Account(client.account().await));
    {
        let client = client.clone();
        let emit = emit.clone();
        tokio::spawn(async move {
            loop {
                match image_auth(&client).await {
                    Ok(auth) => emit.send(Event::ImageAuth(auth)),
                    Err(error) => log::warn!("picture credentials: {error:#}"),
                }
                // The middle tier's token lasts about an hour.
                tokio::time::sleep(std::time::Duration::from_secs(45 * 60)).await;
            }
        });
    }
    let (push_tx, mut push_rx) = unbounded_channel();
    tokio::spawn(trouter::run(client.clone(), push_tx));
    let mut asked: HashSet<String> = HashSet::from([me.mri.clone()]);

    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { return };
                if let Command::Users(mris) = &command {
                    let fresh: Vec<String> = mris.iter().filter(|mri| asked.insert((*mri).clone())).cloned().collect();
                    if fresh.is_empty() {
                        continue;
                    }
                    tokio::spawn(users(client.clone(), fresh, emit.clone()));
                    continue;
                }
                tokio::spawn(handle(client.clone(), command, me.display_name.clone(), emit.clone()));
            }
            push = push_rx.recv() => {
                let Some(push) = push else { continue };
                handle_push(push, &me.mri, &emit);
            }
        }
        // Keep the rotated refresh token for the next launch.
        let account = client.account().await;
        if account.refresh_token != saved {
            saved = account.refresh_token.clone();
            emit.send(Event::Account(account));
        }
    }
}

/// What pictures load with: the middle tier's cookie where it hands one
/// out (personal accounts), its token otherwise.
async fn image_auth(client: &Client) -> anyhow::Result<crate::images::ImageAuth> {
    let session = client.session().await?;
    let cookie = match client.picture_cookie().await {
        Ok(cookie) => Some(cookie),
        Err(error) => {
            log::debug!("picture cookie: {error:#}");
            None
        }
    };
    Ok(crate::images::ImageAuth {
        middle_tier: session.middle_tier,
        origin: client.kind.origin().to_owned(),
        cookie,
        bearer: client.middle_tier_token().await?,
        skype_token: session.skype_token.value,
    })
}

async fn start(client: &Client) -> anyhow::Result<(User, Vec<Chat>, Vec<String>)> {
    let me = client.my_profile().await?;
    let (chats, favorites) = client.chats().await?;
    Ok((me, chats, favorites))
}

async fn users(client: Client, mris: Vec<String>, emit: Emit) {
    let mut found = Vec::new();
    for mri in mris {
        match client.user(&mri).await {
            Ok(user) => found.push(user),
            Err(error) => log::debug!("profile of {mri}: {error:#}"),
        }
    }
    if !found.is_empty() {
        emit.send(Event::Users(found));
    }
}

async fn handle(client: Client, command: Command, name: String, emit: Emit) {
    match command {
        Command::Chats => match client.chats().await {
            Ok((chats, favorites)) => emit.send(Event::Chats { chats, favorites }),
            Err(error) => emit.error("loading chats", &error),
        },
        Command::Messages { chat, older } => {
            let was_older = older.is_some();
            match client.messages(&chat, older.as_deref()).await {
                Ok(page) => emit.send(Event::Messages {
                    chat,
                    messages: page.messages,
                    older: page.older,
                    was_older,
                }),
                Err(error) => {
                    if error.downcast_ref::<SignedOut>().is_some() {
                        emit.error("loading messages", &error);
                    } else {
                        log::warn!("messages of {chat}: {error:#}");
                        emit.send(Event::MessagesFailed { chat, error: error.to_string() });
                    }
                }
            }
        }
        Command::Send { chat, outgoing, client_id } => match client.send(&chat, &outgoing, &client_id, &name).await {
            Ok(id) => emit.send(Event::Sent { chat, client_id, id }),
            Err(error) => emit.send(Event::SendFailed {
                chat,
                client_id,
                error: error.to_string(),
            }),
        },
        Command::SendImage { chat, mut outgoing, client_id, image } => {
            let sent = async {
                let (object, url) = client.upload_image(&chat, &image.name, image.bytes).await?;
                outgoing.html.push_str(&crate::html::image(&url, &object, image.width, image.height));
                outgoing.objects.push(object);
                client.send(&chat, &outgoing, &client_id, &name).await
            };
            match sent.await {
                Ok(id) => emit.send(Event::Sent { chat, client_id, id }),
                Err(error) => emit.send(Event::SendFailed {
                    chat,
                    client_id,
                    error: error.to_string(),
                }),
            }
        }
        Command::StartChat { mri, outgoing, client_id } => {
            let started = async {
                let me = format!("8:{}", client.session().await?.skype_id);
                let chat = client.create_chat(&me, &mri).await?;
                let id = client.send(&chat, &outgoing, &client_id, &name).await?;
                anyhow::Ok((chat, id))
            };
            match started.await {
                Ok((chat, id)) => {
                    emit.send(Event::ChatStarted { mri, chat, client_id, id });
                    if let Ok((chats, favorites)) = client.chats().await {
                        emit.send(Event::Chats { chats, favorites });
                    }
                }
                Err(error) => emit.send(Event::SendFailed {
                    chat: format!("new:{mri}"),
                    client_id,
                    error: error.to_string(),
                }),
            }
        }
        Command::Favorite { chat, add } => match client.favorite(&chat, add).await {
            Ok(()) => {
                if let Ok((chats, favorites)) = client.chats().await {
                    emit.send(Event::Chats { chats, favorites });
                }
            }
            Err(error) => emit.error("changing Favorites", &error),
        },
        Command::Mute { chat, muted } => {
            if let Err(error) = client.mute(&chat, muted).await {
                emit.error(if muted { "muting" } else { "unmuting" }, &error);
            }
        }
        Command::Hide { chat, at } => {
            if let Err(error) = client.hide(&chat, at).await {
                emit.error("hiding the chat", &error);
            }
        }
        Command::Bookmark { chat, from } => {
            let from = from.as_ref().map(|(id, client_id)| (id.as_str(), client_id.as_str()));
            if let Err(error) = client.bookmark(&chat, from).await {
                emit.error("marking the chat", &error);
            }
        }
        Command::SearchUsers(query) => match client.search_users(&query).await {
            Ok(users) => emit.send(Event::SearchResults { query, users }),
            Err(error) => log::warn!("searching people: {error:#}"),
        },
        Command::Presence(mris) => match client.presence(&mris).await {
            Ok(presence) => emit.send(Event::Presence(presence)),
            Err(error) => log::debug!("presence: {error:#}"),
        },
        Command::Activity => match client.activity().await {
            Ok(items) => emit.send(Event::Activity(items)),
            Err(error) => log::warn!("activity: {error:#}"),
        },
        Command::Edit { chat, id, html } => {
            if let Err(error) = client.edit(&chat, &id, &html, &name).await {
                emit.error("editing the message", &error);
            }
        }
        Command::Delete { chat, id } => {
            if let Err(error) = client.delete(&chat, &id).await {
                emit.error("deleting the message", &error);
            }
        }
        Command::React { chat, id, key, add } => {
            if let Err(error) = client.react(&chat, &id, &key, add).await {
                emit.error("reacting", &error);
            }
        }
        Command::MarkRead { chat, id, client_id } => {
            if let Err(error) = client.mark_read(&chat, &id, &client_id).await {
                log::debug!("marking {chat} read: {error:#}");
            }
        }
        Command::Typing { chat } => {
            if let Err(error) = client.typing(&chat, &name).await {
                log::debug!("typing in {chat}: {error:#}");
            }
        }
        Command::Users(_) => {}
    }
}

/// The chat a notification is about, from its id or its link.
fn chat_of(resource: &Value) -> Option<String> {
    resource["conversationid"]
        .as_str()
        .or_else(|| resource["conversationId"].as_str())
        .map(str::to_owned)
        .or_else(|| {
            resource["conversationLink"]
                .as_str()
                .and_then(|link| link.rsplit_once("/conversations/"))
                .map(|(_, id)| id.split('/').next().unwrap_or(id).to_owned())
        })
}

fn handle_push(push: Push, me: &str, emit: &Emit) {
    match push {
        Push::Connected => {
            log::info!("trouter: connected");
            emit.send(Event::Live(true));
        }
        Push::Resync => emit.send(Event::Live(false)),
        Push::Message { resource, update } => {
            let Some(chat) = chat_of(&resource) else { return };
            if chat == "48:notifications" {
                if let Some(item) = Activity::from_json(&resource) {
                    emit.send(Event::ActivityItem(item));
                }
                return;
            }
            let kind = resource["messagetype"].as_str().unwrap_or_default();
            if kind == "Control/Typing" {
                let from = resource["from"].as_str().map(crate::model::mri_from_link).unwrap_or_default();
                if from != me {
                    emit.send(Event::Typing {
                        chat,
                        name: resource["imdisplayname"].as_str().unwrap_or_default().to_owned(),
                        from,
                    });
                }
                return;
            }
            if let Some(message) = Message::from_json(&resource) {
                log::debug!("trouter: message {} in {chat} (update: {update})", message.id);
                emit.send(Event::Message { chat, message, update });
            }
        }
        Push::Conversation(resource) => {
            let Some(chat) = resource["id"].as_str().map(str::to_owned) else { return };
            // `id;time;client id` of the newest message read.
            if let Some(horizon) = resource["properties"]["consumptionhorizon"]
                .as_str()
                .and_then(|value| value.split(';').next())
                .and_then(|id| id.parse::<i64>().ok())
            {
                emit.send(Event::Horizon { chat, horizon });
            }
        }
    }
}

/// Starts signing in: a device code to show, and a task that waits for the
/// person to approve it in the browser.
pub fn start_sign_in(runtime: &tokio::runtime::Handle, ctx: egui::Context, kind: auth::Kind) -> mpsc::Receiver<SignIn> {
    let (tx, rx) = mpsc::channel();
    runtime.spawn(async move {
        let http = auth::http();
        let send = |step: SignIn| {
            let _ = tx.send(step);
            ctx.request_repaint();
        };
        let code = match auth::start_device_code(&http, kind).await {
            Ok(code) => code,
            Err(error) => {
                send(SignIn::Failed(format!("{error:#}")));
                return;
            }
        };
        send(SignIn::Code(code.clone()));
        match auth::finish_device_code(&http, &code).await {
            Ok(account) => send(SignIn::Done(account)),
            Err(error) => send(SignIn::Failed(format!("{error:#}"))),
        }
    });
    rx
}

pub enum SignIn {
    Code(auth::DeviceCode),
    Done(Account),
    Failed(String),
}
