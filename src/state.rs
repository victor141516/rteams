//! The signed-in account's state: people, chats, the messages loaded so
//! far, what is being typed, and the backend it all comes from.

use std::collections::HashMap;

use crate::auth::Account;
use crate::backend::{Backend, Command, Event};
use crate::images::RemoteImages;
use crate::model::{Chat, ChatKind, Delivery, Message, User};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Ready,
    /// The account must sign in again.
    SignedOut(String),
    Failed(String),
}

/// A chat's history as far as it has loaded.
#[derive(Default)]
pub struct History {
    /// Oldest first.
    pub messages: Vec<Message>,
    pub older: Option<String>,
    pub loading: bool,
    pub loading_older: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

/// The chat list's quick filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Unread,
    Meetings,
    Unmuted,
}

pub struct State {
    backend: Backend,
    pub status: Status,
    pub me: User,
    pub users: HashMap<String, User>,
    pub chats: Vec<Chat>,
    pub histories: HashMap<String, History>,
    pub current: Option<String>,
    pub drafts: HashMap<String, String>,
    /// Who is typing where, until when (`ctx` time).
    pub typing: HashMap<String, (String, f64)>,
    pub live: bool,
    pub filter: Option<Filter>,
    /// The chat list's search text, when its search box is open.
    pub search: Option<String>,
    /// The message being edited in the composer: chat and id.
    pub editing: Option<(String, String)>,
    /// The latest failure to tell the person about, and when it happened.
    pub notice: Option<(String, f64)>,
    pub favorites_open: bool,
    pub chats_open: bool,
    /// When you last told the open chat you were typing.
    typing_sent: f64,
    /// Whether the window has the focus (messages arriving in the open
    /// chat are read only then).
    focused: bool,
    now: f64,
}

impl State {
    pub fn new(account: Account, runtime: &tokio::runtime::Handle, ctx: &egui::Context) -> Self {
        Self {
            backend: Backend::start(account, runtime, ctx.clone()),
            status: Status::Connecting,
            me: User::default(),
            users: HashMap::new(),
            chats: Vec::new(),
            histories: HashMap::new(),
            current: None,
            drafts: HashMap::new(),
            typing: HashMap::new(),
            live: false,
            filter: None,
            search: None,
            editing: None,
            notice: None,
            favorites_open: true,
            chats_open: true,
            typing_sent: 0.0,
            focused: true,
            now: 0.0,
        }
    }

    /// Applies what the backend reported since the last frame.
    pub fn poll(&mut self, ctx: &egui::Context, images: &RemoteImages) {
        self.now = ctx.input(|input| input.time);
        self.focused = ctx.input(|input| input.focused);
        while let Ok(event) = self.backend.events.try_recv() {
            self.event(event, images);
        }
        // What is on screen while the window has the focus is read.
        if self.focused
            && let Some(chat) = self.current.clone()
        {
            self.mark_read(&chat);
        }
        let now = self.now;
        self.typing.retain(|_, (_, until)| *until > now);
        if let Some(until) = self.typing.values().map(|(_, until)| *until).reduce(f64::min) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.1)));
        }
    }

    fn event(&mut self, event: Event, images: &RemoteImages) {
        match event {
            Event::Ready { me, chats, favorites } => {
                self.me = me.clone();
                self.users.insert(me.mri.clone(), me);
                self.set_chats(chats, &favorites);
                self.status = Status::Ready;
                if self.current.is_none()
                    && let Some(first) = self.sorted_chats().first().map(|chat| chat.id.clone())
                {
                    self.open(&first);
                }
            }
            Event::Chats { chats, favorites } => self.set_chats(chats, &favorites),
            Event::Messages { chat, messages, older, was_older } => {
                let history = self.histories.entry(chat.clone()).or_default();
                history.loading = false;
                history.loading_older = false;
                history.loaded = true;
                history.error = None;
                history.older = older;
                if was_older {
                    let mut merged = messages;
                    merged.retain(|m| !history.messages.iter().any(|old| old.id == m.id));
                    merged.append(&mut history.messages);
                    history.messages = merged;
                } else {
                    // Keep messages still being sent.
                    let pending: Vec<Message> = history
                        .messages
                        .drain(..)
                        .filter(|m| m.delivery != Delivery::Sent && !messages.iter().any(|n| n.client_id == m.client_id))
                        .collect();
                    history.messages = messages;
                    history.messages.extend(pending);
                }
                let senders: Vec<String> = history.messages.iter().map(|m| m.from.clone()).collect();
                self.want_users(senders);
                if let Some(newest) = self.histories[&chat].messages.iter().rev().find(|m| m.delivery == Delivery::Sent).cloned()
                    && let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat)
                {
                    entry.bump(&newest);
                }
            }
            Event::MessagesFailed { chat, error } => {
                let history = self.histories.entry(chat).or_default();
                history.loading = false;
                history.loading_older = false;
                history.error = Some(error);
            }
            Event::Message { chat, message, update } => self.arrived(chat, message, update),
            Event::Horizon { chat, horizon } => {
                if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
                    entry.horizon = entry.horizon.max(horizon);
                    if entry.last.as_ref().is_none_or(|last| last.time <= entry.horizon) || horizon >= entry.activity {
                        entry.read = true;
                    }
                }
            }
            Event::Typing { chat, from, name } => {
                let name = self.users.get(&from).map_or(name, |user| user.display_name.clone());
                self.typing.insert(chat, (name, self.now + 6.0));
            }
            Event::Sent { chat, client_id, id } => {
                if let Some(history) = self.histories.get_mut(&chat)
                    && let Some(message) = history.messages.iter_mut().find(|m| m.client_id == client_id)
                {
                    message.id = id;
                    message.delivery = Delivery::Sent;
                }
            }
            Event::SendFailed { chat, client_id, error } => {
                if let Some(history) = self.histories.get_mut(&chat)
                    && let Some(message) = history.messages.iter_mut().find(|m| m.client_id == client_id)
                {
                    message.delivery = Delivery::Failed;
                }
                self.notice = Some((format!("Couldn't send: {error}"), self.now));
            }
            Event::Users(users) => {
                for user in users {
                    self.users.insert(user.mri.clone(), user);
                }
            }
            Event::ImageAuth { cookie, skype_token } => images.set_credentials(cookie, skype_token),
            Event::Live(live) => {
                if live && !self.live {
                    // Back after a gap: fetch what arrived meanwhile.
                    self.backend.send(Command::Chats);
                    if let Some(chat) = self.current.clone() {
                        self.backend.send(Command::Messages { chat, older: None });
                    }
                }
                self.live = live;
            }
            Event::Account(account) => {
                if let Err(error) = crate::auth::save(&account) {
                    log::error!("saving the account: {error:#}");
                }
            }
            Event::SignedOut(reason) => self.status = Status::SignedOut(reason),
            Event::Error(error) => {
                if self.status == Status::Connecting {
                    self.status = Status::Failed(error.clone());
                }
                self.notice = Some((error, self.now));
            }
        }
    }

    fn set_chats(&mut self, chats: Vec<Chat>, favorites: &[String]) {
        let notes = self
            .chats
            .iter()
            .find(|chat| chat.kind == ChatKind::Notes)
            .cloned()
            .unwrap_or_else(|| Chat::notes(&self.me.mri));
        self.chats = chats;
        if !self.chats.iter().any(|chat| chat.kind == ChatKind::Notes) {
            self.chats.push(notes);
        }
        for chat in &mut self.chats {
            chat.favorite = favorites.contains(&chat.id);
        }
        let mut people: Vec<String> = Vec::new();
        for chat in &self.chats {
            people.extend(chat.members.iter().cloned());
        }
        self.want_users(people);
    }

    /// Asks for the profiles of the people among `mris` not known yet.
    fn want_users(&self, mut mris: Vec<String>) {
        mris.retain(|mri| !mri.is_empty() && mri.starts_with("8:") && !self.users.contains_key(mri));
        mris.sort();
        mris.dedup();
        if !mris.is_empty() {
            self.backend.send(Command::Users(mris));
        }
    }

    fn arrived(&mut self, chat: String, message: Message, update: bool) {
        if !self.chats.iter().any(|c| c.id == chat) {
            // A chat that started elsewhere.
            self.backend.send(Command::Chats);
        }
        let from_me = message.from == self.me.mri;
        let open = self.current.as_deref() == Some(chat.as_str());
        if let Some(history) = self.histories.get_mut(&chat) {
            let existing = history
                .messages
                .iter()
                .position(|m| m.id == message.id || (!message.client_id.is_empty() && m.client_id == message.client_id));
            match existing {
                Some(index) => history.messages[index] = message.clone(),
                None if !update => {
                    let at = history.messages.partition_point(|m| m.number() <= message.number());
                    history.messages.insert(at, message.clone());
                }
                None => {}
            }
        }
        self.want_users(vec![message.from.clone()]);
        if update {
            return;
        }
        if !from_me {
            self.typing.remove(&chat);
        }
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.bump(&message);
            entry.hidden = false;
            if !from_me && !(open && self.focused) {
                entry.read = false;
            }
        }
    }

    // --- What the interface asks for

    pub fn open(&mut self, chat: &str) {
        self.current = Some(chat.to_owned());
        self.editing = None;
        let history = self.histories.entry(chat.to_owned()).or_default();
        if !history.loading {
            history.loading = true;
            self.backend.send(Command::Messages {
                chat: chat.to_owned(),
                older: None,
            });
        }
    }

    pub fn load_older(&mut self, chat: &str) {
        let Some(history) = self.histories.get_mut(chat) else { return };
        if history.loading_older || history.loading {
            return;
        }
        let Some(older) = history.older.clone() else { return };
        history.loading_older = true;
        self.backend.send(Command::Messages {
            chat: chat.to_owned(),
            older: Some(older),
        });
    }

    /// Marks the chat read up to its newest message (once it has loaded).
    fn mark_read(&mut self, chat: &str) {
        let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) else { return };
        let newest = self
            .histories
            .get(chat)
            .and_then(|h| h.messages.iter().rev().find(|m| m.delivery == Delivery::Sent));
        let was_unread = !entry.read;
        entry.read = true;
        if let Some(newest) = newest
            && (was_unread || newest.number() > entry.horizon)
        {
            entry.horizon = newest.number();
            self.backend.send(Command::MarkRead {
                chat: chat.to_owned(),
                id: newest.id.clone(),
                client_id: newest.client_id.clone(),
            });
        }
    }

    /// Sends what was typed, or saves the edit of a message.
    pub fn send(&mut self, chat: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let html = crate::html::compose(text);
        if let Some((edit_chat, id)) = self.editing.take()
            && edit_chat == chat
        {
            if let Some(history) = self.histories.get_mut(chat)
                && let Some(message) = history.messages.iter_mut().find(|m| m.id == id)
            {
                message.body = crate::model::Body::Rich(crate::html::parse(&html));
                message.edited = Some(chrono::Utc::now().timestamp_millis());
            }
            self.backend.send(Command::Edit {
                chat: chat.to_owned(),
                id,
                html,
            });
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let client_id = format!("{now}{}", now % 997);
        let message = Message {
            id: client_id.clone(),
            client_id: client_id.clone(),
            from: self.me.mri.clone(),
            name: self.me.display_name.clone(),
            time: now,
            edited: None,
            body: crate::model::Body::Rich(crate::html::parse(&html)),
            reactions: Vec::new(),
            delivery: Delivery::Sending,
        };
        if let Some(entry) = self.chats.iter_mut().find(|c| c.id == chat) {
            entry.bump(&message);
        }
        self.histories.entry(chat.to_owned()).or_default().messages.push(message);
        self.backend.send(Command::Send {
            chat: chat.to_owned(),
            html,
            client_id,
        });
    }

    /// Tells the chat you are typing, at most every few seconds.
    pub fn typed(&mut self, chat: &str) {
        if self.now - self.typing_sent > 4.0 {
            self.typing_sent = self.now;
            self.backend.send(Command::Typing { chat: chat.to_owned() });
        }
    }

    pub fn delete(&mut self, chat: &str, id: &str) {
        if let Some(history) = self.histories.get_mut(chat)
            && let Some(message) = history.messages.iter_mut().find(|m| m.id == id)
        {
            message.body = crate::model::Body::Deleted;
            message.reactions.clear();
        }
        self.backend.send(Command::Delete {
            chat: chat.to_owned(),
            id: id.to_owned(),
        });
    }

    /// Adds your reaction `key` to the message, or takes it back.
    pub fn toggle_reaction(&mut self, chat: &str, id: &str, key: &str) {
        let me = self.me.mri.clone();
        let Some(history) = self.histories.get_mut(chat) else { return };
        let Some(message) = history.messages.iter_mut().find(|m| m.id == id) else { return };
        let add = !message
            .reactions
            .iter()
            .any(|r| r.key == key && r.users.contains(&me));
        if add {
            match message.reactions.iter_mut().find(|r| r.key == key) {
                Some(reaction) => reaction.users.push(me),
                None => message.reactions.push(crate::model::Reaction {
                    key: key.to_owned(),
                    users: vec![me],
                }),
            }
        } else {
            for reaction in &mut message.reactions {
                if reaction.key == key {
                    reaction.users.retain(|user| *user != me);
                }
            }
            message.reactions.retain(|r| !r.users.is_empty());
        }
        self.backend.send(Command::React {
            chat: chat.to_owned(),
            id: id.to_owned(),
            key: key.to_owned(),
            add,
        });
    }

    /// Starts editing your message in the composer.
    pub fn start_edit(&mut self, chat: &str, id: &str) {
        let Some(message) = self
            .histories
            .get(chat)
            .and_then(|h| h.messages.iter().find(|m| m.id == id))
        else {
            return;
        };
        let crate::model::Body::Rich(blocks) = &message.body else { return };
        let text = blocks
            .iter()
            .map(crate::html::plain_block)
            .collect::<Vec<_>>()
            .join("\n");
        self.drafts.insert(chat.to_owned(), text);
        self.editing = Some((chat.to_owned(), id.to_owned()));
    }

    pub fn cancel_edit(&mut self) {
        if let Some((chat, _)) = self.editing.take() {
            self.drafts.remove(&chat);
        }
    }

    // --- Reading

    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    pub fn name_of(&self, mri: &str) -> String {
        self.users
            .get(mri)
            .map(|user| user.display_name.clone())
            .unwrap_or_else(|| crate::model::short_id(mri).to_owned())
    }

    /// Someone's picture, once their profile is here (until then their
    /// initials stand in).
    pub fn picture(&self, mri: &str) -> Option<String> {
        let user = self.users.get(mri)?;
        Some(crate::teams::api::picture_url(mri, &user.display_name, user.image_uri.as_deref()))
    }

    /// A chat's name as the list and the header show it.
    pub fn title(&self, chat: &Chat) -> String {
        match chat.kind {
            ChatKind::Notes => format!("{} (You)", self.me.display_name),
            _ if chat.title.is_some() => chat.title.clone().unwrap_or_default(),
            _ => {
                let names: Vec<String> = chat
                    .others(&self.me.mri)
                    .map(|mri| self.name_of(mri))
                    .collect();
                if names.is_empty() {
                    "Chat".to_owned()
                } else {
                    names.join(", ")
                }
            }
        }
    }

    /// The person a one-on-one chat is with (yourself in your notes).
    pub fn peer(&self, chat: &Chat) -> Option<String> {
        match chat.kind {
            ChatKind::Notes => Some(self.me.mri.clone()),
            ChatKind::OneOnOne => chat.others(&self.me.mri).next().map(str::to_owned),
            _ => None,
        }
    }

    /// The chats to list, newest first, after the filter and the search.
    pub fn sorted_chats(&self) -> Vec<&Chat> {
        let query = self.search.as_deref().map(str::to_lowercase).unwrap_or_default();
        let mut chats: Vec<&Chat> = self
            .chats
            .iter()
            .filter(|chat| !chat.hidden || chat.favorite)
            .filter(|chat| match self.filter {
                Some(Filter::Unread) => !chat.read,
                Some(Filter::Meetings) => chat.kind == ChatKind::Meeting,
                Some(Filter::Unmuted) => !chat.muted,
                None => true,
            })
            .filter(|chat| query.is_empty() || self.title(chat).to_lowercase().contains(&query))
            .collect();
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.activity));
        chats
    }

    pub fn unread_count(&self) -> usize {
        self.chats.iter().filter(|chat| !chat.read && !chat.hidden).count()
    }

    pub fn now(&self) -> f64 {
        self.now
    }
}
