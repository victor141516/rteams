//! Chats, messages and people, read from the chat service's JSON.

use serde_json::Value;

use crate::html::{self, Block};

/// A Teams user, by MRI (`8:live:someone`, `8:someone`).
#[derive(Clone, Debug, Default)]
pub struct User {
    pub mri: String,
    pub display_name: String,
    pub email: String,
    /// The picture Teams keeps of them, when they set one.
    pub image_uri: Option<String>,
}

impl User {
    /// From the middle tier's profile (`/beta/users/{mri}` or `users/me`).
    pub fn from_profile(value: &Value) -> Option<Self> {
        let mri = value["mri"].as_str().filter(|mri| !mri.is_empty())?.to_owned();
        let given = value["givenName"].as_str().unwrap_or_default();
        let surname = value["surname"].as_str().unwrap_or_default();
        let display_name = value["displayName"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{given} {surname}").trim().to_owned());
        Some(Self {
            display_name: if display_name.is_empty() { short_id(&mri).to_owned() } else { display_name },
            email: value["email"]
                .as_str()
                .or_else(|| value["emailsInfo"][0]["address"].as_str())
                .unwrap_or_default()
                .to_owned(),
            image_uri: value["imageUri"]
                .as_str()
                .filter(|uri| !uri.is_empty())
                .map(str::to_owned),
            mri,
        })
    }
}

/// The part of an MRI after its network prefix: `8:live:ana` → `ana`.
pub fn short_id(mri: &str) -> &str {
    mri.rsplit(':').next().unwrap_or(mri)
}

/// The MRI at the end of a contact link
/// (`https://…/v1/users/ME/contacts/8:someone`).
pub fn mri_from_link(link: &str) -> String {
    link.rsplit_once("/contacts/")
        .map_or(link, |(_, mri)| mri)
        .to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKind {
    OneOnOne,
    Group,
    Meeting,
    /// Your own chat with yourself ("Name (You)").
    Notes,
}

#[derive(Clone, Debug)]
pub struct Chat {
    pub id: String,
    pub kind: ChatKind,
    /// The chat's own name; one-on-one chats are named after the other
    /// person.
    pub title: Option<String>,
    pub members: Vec<String>,
    pub last: Option<Preview>,
    /// When anything last happened, in milliseconds (the sort key).
    pub activity: i64,
    pub read: bool,
    /// The newest message read, in milliseconds.
    pub horizon: i64,
    pub hidden: bool,
    /// Until when the history was hidden ("Hide" in Teams), in
    /// milliseconds: older messages are not shown.
    pub history_hidden: i64,
    pub muted: bool,
    pub favorite: bool,
    /// Who can no longer be written to (a disabled chat).
    pub disabled: bool,
}

/// The newest message, as the chat list shows it.
#[derive(Clone, Debug)]
pub struct Preview {
    pub from: String,
    pub name: String,
    pub text: String,
    pub time: i64,
}

impl Chat {
    /// From the chat service aggregator's `chats` list.
    pub fn from_csa(value: &Value) -> Option<Self> {
        let id = value["id"].as_str()?.to_owned();
        let kind = match value["chatType"].as_str().unwrap_or_default() {
            "meeting" => ChatKind::Meeting,
            _ if value["isOneOnOne"].as_bool().unwrap_or(false) => ChatKind::OneOnOne,
            _ if id.starts_with("48:notes") => ChatKind::Notes,
            _ => ChatKind::Group,
        };
        let last = &value["lastMessage"];
        let last = last["id"].as_str().map(|_| Preview {
            from: last["from"].as_str().map(mri_from_link).unwrap_or_default(),
            name: last["imDisplayName"].as_str().unwrap_or_default().to_owned(),
            text: preview_text(
                last["messageType"].as_str().unwrap_or_default(),
                last["content"].as_str().unwrap_or_default(),
            ),
            time: last["composeTime"]
                .as_str()
                .or_else(|| last["originalArrivalTime"].as_str())
                .map_or(0, parse_time),
        });
        let horizon = value["consumptionHorizon"]["originalArrivalTime"].as_i64().unwrap_or(0);
        let created = value["createdAt"].as_str().map_or(0, parse_time);
        let history_hidden = value["historyHiddenTime"].as_str().map_or(0, parse_time);
        let last_time = last.as_ref().map_or(0, |last| last.time);
        Some(Self {
            kind,
            title: value["title"]
                .as_str()
                .filter(|title| !title.is_empty())
                .map(str::to_owned),
            members: value["members"]
                .as_array()
                .map(|members| {
                    members
                        .iter()
                        .filter_map(|member| member["mri"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            activity: last.as_ref().map_or(created, |last| last.time).max(created),
            read: value["isRead"].as_bool().unwrap_or(true),
            horizon,
            // Teams' list leaves out chats without messages (meetings
            // never written in), deleted ones and the ones you hid until
            // their next message; its `hidden` flag it ignores.
            hidden: value["isEmptyConversation"].as_bool().unwrap_or(false)
                || value["isConversationDeleted"].as_bool().unwrap_or(false)
                || (history_hidden > 0 && last_time <= history_hidden),
            history_hidden,
            // Teams mutes a chat by turning its alerts off.
            muted: value["alerts"].as_bool() == Some(false) || value["isMuted"].as_bool().unwrap_or(false),
            favorite: false,
            disabled: value["isDisabled"].as_bool().unwrap_or(false) || value["isMessagingDisabled"].as_bool().unwrap_or(false),
            last,
            id,
        })
    }

    /// The chat with yourself, which the aggregator leaves out.
    pub fn notes(me: &str) -> Self {
        Self {
            id: "48:notes".into(),
            kind: ChatKind::Notes,
            title: None,
            members: vec![me.to_owned()],
            last: None,
            activity: 0,
            read: true,
            horizon: 0,
            hidden: false,
            history_hidden: 0,
            muted: false,
            favorite: true,
            disabled: false,
        }
    }

    /// The chat being started with `mri`, until it exists.
    pub fn draft(id: &str, me: &str, mri: &str) -> Self {
        Self {
            id: id.to_owned(),
            kind: ChatKind::OneOnOne,
            members: vec![me.to_owned(), mri.to_owned()],
            favorite: false,
            ..Self::notes(me)
        }
    }

    /// The other people in the chat.
    pub fn others<'a>(&'a self, me: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.members.iter().map(String::as_str).filter(move |mri| *mri != me)
    }

    /// Takes the newest message as the chat's preview when it is newer.
    pub fn bump(&mut self, message: &Message) {
        if message.time < self.last.as_ref().map_or(0, |last| last.time) {
            return;
        }
        let text = match &message.body {
            Body::Rich(blocks) => {
                let mut text = String::new();
                for block in blocks {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(&html::plain_block(block).replace('\n', " "));
                }
                text
            }
            // Teams' list shows calls and chat changes without a preview.
            Body::Call(_) | Body::Event(_) => String::new(),
            Body::Deleted => "This message has been deleted.".into(),
        };
        self.last = Some(Preview {
            from: message.from.clone(),
            name: message.name.clone(),
            text,
            time: message.time,
        });
        self.activity = self.activity.max(message.time);
    }
}

/// An entry of the Activity feed (the `48:notifications` stream): who did
/// what, and in which chat.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub id: String,
    pub from: String,
    pub name: String,
    pub chat: String,
    pub text: String,
    pub time: i64,
}

impl Activity {
    pub fn from_json(value: &Value) -> Option<Self> {
        let chat = value["clumpId"].as_str().filter(|id| !id.is_empty())?.to_owned();
        let content = value["content"].as_str().unwrap_or_default();
        Some(Self {
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            from: value["from"].as_str().map(mri_from_link).unwrap_or_default(),
            name: value["imdisplayname"].as_str().unwrap_or_default().to_owned(),
            chat,
            text: html::plain(content).replace('\n', " "),
            time: value["originalarrivaltime"]
                .as_str()
                .or_else(|| value["composetime"].as_str())
                .map_or(0, parse_time),
        })
    }
}

/// One line of a message's text for the chat list.
pub fn preview_text(kind: &str, content: &str) -> String {
    match kind {
        "Event/Call" => String::new(),
        "Text" => html::emoticons(content).replace('\n', " "),
        "RichText" if !content.contains('<') => html::emoticons(&html::decode(content)).replace('\n', " "),
        _ if kind.starts_with("ThreadActivity/") => String::new(),
        _ => html::plain(content).replace('\n', " "),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Rich(Vec<Block>),
    Call(Call),
    /// A line about the chat itself (people joining, a new name).
    Event(String),
    Deleted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub ended: bool,
    /// How long it lasted, in seconds.
    pub duration: Option<u64>,
}

impl Call {
    fn parse(content: &str) -> Self {
        let ended = content.contains("<ended/>") || content.contains("callEnded");
        let duration = content
            .split("<duration>")
            .nth(1)
            .and_then(|rest| rest.split('<').next())
            .and_then(|value| value.trim().parse::<f64>().ok())
            .map(|seconds| seconds as u64);
        Self { ended, duration }
    }

    /// "Meeting ended: 1h 11s", "Call started", as Teams writes them.
    pub fn summary(&self, meeting: bool) -> String {
        let what = if meeting { "Meeting" } else { "Call" };
        match (self.ended, self.duration) {
            (true, Some(seconds)) => format!("{what} ended: {}", duration_label(seconds)),
            (true, None) => format!("{what} ended"),
            (false, _) => format!("{what} started"),
        }
    }
}

/// `1h 7m 26s`, leaving out the parts that are zero.
pub fn duration_label(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h}h"));
    }
    if m > 0 {
        parts.push(format!("{m}m"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s}s"));
    }
    parts.join(" ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub key: String,
    pub users: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    Sending,
    Failed,
}

/// A file shared in a message (Teams keeps it in OneDrive), with the
/// picture of an image.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRef {
    pub name: String,
    /// Where it opens in the browser.
    pub url: String,
    pub preview: Option<ImagePreview>,
}

/// An image's preview on the media service.
#[derive(Clone, Debug, PartialEq)]
pub struct ImagePreview {
    pub url: String,
    pub width: f32,
    pub height: f32,
}

fn files(value: &Value) -> Vec<FileRef> {
    let parsed;
    let list = match value {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).unwrap_or_default();
            &parsed
        }
        other => other,
    };
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item["fileName"].as_str().or_else(|| item["title"].as_str())?.to_owned();
                    let info = &item["fileInfo"];
                    let url = info["shareUrl"]
                        .as_str()
                        .or_else(|| info["fileUrl"].as_str())
                        .or_else(|| item["objectUrl"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    let preview = &item["filePreview"];
                    let preview = preview["previewUrl"].as_str().map(|url| ImagePreview {
                        url: url.to_owned(),
                        width: preview["previewWidth"].as_f64().unwrap_or(0.0) as f32,
                        height: preview["previewHeight"].as_f64().unwrap_or(0.0) as f32,
                    });
                    Some(FileRef { name, url, preview })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// The server's id (its arrival time in milliseconds), or the client's
    /// id while it is being sent.
    pub id: String,
    pub client_id: String,
    pub from: String,
    /// The sender's name as written on the message.
    pub name: String,
    pub time: i64,
    pub edited: Option<i64>,
    pub body: Body,
    pub reactions: Vec<Reaction>,
    pub files: Vec<FileRef>,
    /// The previews of the links in it.
    pub links: Vec<html::LinkCard>,
    pub delivery: Delivery,
}

impl Message {
    /// From the chat service (`messages` lists and Trouter events).
    /// Typing and other control messages give `None`.
    pub fn from_json(value: &Value) -> Option<Self> {
        let kind = value["messagetype"].as_str().unwrap_or_default();
        if kind.starts_with("Control/") {
            return None;
        }
        let content = value["content"].as_str().unwrap_or_default();
        let properties = &value["properties"];
        let deleted = properties["deletetime"].as_str().is_some_and(|t| t != "0")
            || properties["deletetime"].as_i64().is_some_and(|t| t > 0)
            || (content.is_empty() && kind.starts_with("RichText") && properties["deletetime"].is_string());
        let body = if deleted {
            Body::Deleted
        } else {
            match kind {
                "Event/Call" => Body::Call(Call::parse(content)),
                // Skype's plain messages, with its `(wave)` emoticons.
                "Text" | "RichText" if !content.contains('<') => {
                    Body::Rich(html::from_plain(&html::emoticons(&html::decode(content))))
                }
                _ if kind.starts_with("ThreadActivity/") => {
                    let meeting = value["conversationid"].as_str().is_some_and(|id| id.starts_with("19:meeting_"));
                    Body::Event(thread_activity(kind, content, meeting)?)
                }
                _ if kind.starts_with("RichText") => Body::Rich(html::parse(content)),
                _ => return None,
            }
        };
        let edited = properties["edittime"]
            .as_str()
            .and_then(|t| t.parse::<i64>().ok())
            .or_else(|| properties["edittime"].as_i64())
            .filter(|t| *t > 0);
        let time = value["composetime"]
            .as_str()
            .or_else(|| value["originalarrivaltime"].as_str())
            .map_or(0, parse_time);
        Some(Self {
            id: value["id"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| value["id"].as_i64().map(|id| id.to_string()))
                .unwrap_or_default(),
            client_id: value["clientmessageid"].as_str().unwrap_or_default().to_owned(),
            from: value["from"].as_str().map(mri_from_link).unwrap_or_default(),
            name: value["imdisplayname"].as_str().unwrap_or_default().to_owned(),
            time,
            edited,
            reactions: reactions(&properties["emotions"]),
            files: if deleted { Vec::new() } else { files(&properties["files"]) },
            links: if deleted {
                Vec::new()
            } else {
                html::link_cards(&properties["links"], &properties["urlpreviews"])
            },
            body,
            delivery: Delivery::Sent,
        })
    }

    /// The server's numeric id, for ordering and read marks.
    pub fn number(&self) -> i64 {
        self.id.parse().unwrap_or(self.time)
    }

    /// Whether it draws as a bubble (people's messages) rather than a line
    /// about the chat.
    pub fn is_bubble(&self) -> bool {
        matches!(self.body, Body::Rich(_) | Body::Deleted)
    }
}

fn reactions(value: &Value) -> Vec<Reaction> {
    // Sometimes a JSON string holding the list.
    let parsed;
    let list = match value {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).unwrap_or_default();
            &parsed
        }
        other => other,
    };
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let key = item["key"].as_str()?.to_owned();
                    let users: Vec<String> = item["users"]
                        .as_array()?
                        .iter()
                        .filter_map(|user| user["mri"].as_str().map(str::to_owned))
                        .collect();
                    (!users.is_empty()).then_some(Reaction { key, users })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The emoji a reaction key stands for: Teams' six named reactions, or the
/// code points a key like `1f600_grinningface` starts with.
pub fn reaction_emoji(key: &str) -> String {
    match key {
        "like" => "👍".into(),
        "heart" => "❤️".into(),
        "laugh" => "😆".into(),
        "surprised" => "😮".into(),
        "sad" => "😢".into(),
        "angry" => "😠".into(),
        _ => {
            let codes = key.split('_').next().unwrap_or_default();
            let emoji: String = codes
                .split('-')
                .filter_map(|code| u32::from_str_radix(code, 16).ok().and_then(char::from_u32))
                .collect();
            if emoji.is_empty() {
                emojis::get_by_shortcode(key).map_or_else(|| "🙂".into(), |e| e.as_str().to_owned())
            } else {
                emoji
            }
        }
    }
}

/// The reaction key Teams gives an emoji: one of its six names, or the code
/// points and the emoji's name, like `1f600_grinningface`.
pub fn reaction_key(emoji: &str) -> String {
    let named = [("👍", "like"), ("❤️", "heart"), ("😆", "laugh"), ("😮", "surprised"), ("😢", "sad"), ("😠", "angry")];
    if let Some((_, key)) = named.iter().find(|(e, _)| *e == emoji) {
        return (*key).to_owned();
    }
    let codes: Vec<String> = emoji.chars().filter(|c| *c != '\u{fe0f}').map(|c| format!("{:x}", c as u32)).collect();
    let name: String = emojis::get(emoji)
        .map(|e| e.name().chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase())
        .unwrap_or_default();
    format!("{}_{name}", codes.join("-"))
}

/// The text of a `ThreadActivity/*` message, or `None` to leave it out.
fn thread_activity(kind: &str, content: &str, meeting: bool) -> Option<String> {
    let names = |content: &str| -> Vec<String> {
        if let Ok(json) = serde_json::from_str::<Value>(content) {
            return json["members"]
                .as_array()
                .map(|members| {
                    members
                        .iter()
                        .filter_map(|member| {
                            let id = member["id"].as_str().unwrap_or_default();
                            let name = member["friendlyname"]
                                .as_str()
                                .filter(|name| !name.is_empty())
                                .map(str::to_owned)
                                .unwrap_or_else(|| short_id(id).to_owned());
                            (!name.is_empty()).then(|| {
                                if id.starts_with("8:guest:") { format!("{name} (Guest)") } else { name }
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        content
            .split("<target>")
            .skip(1)
            .filter_map(|rest| rest.split('<').next())
            .map(|mri| short_id(mri).to_owned())
            .collect()
    };
    match kind {
        "ThreadActivity/MemberJoined" => {
            let names = names(content);
            let what = if meeting { "invited to the meeting" } else { "added to the chat" };
            let verb = if names.len() > 1 { "were" } else { "was" };
            (!names.is_empty()).then(|| format!("{} {verb} {what}.", names.join(", ")))
        }
        "ThreadActivity/AddMember" => {
            let names = names(content);
            let verb = if names.len() > 1 { "were" } else { "was" };
            (!names.is_empty()).then(|| format!("{} {verb} added to the chat.", names.join(", ")))
        }
        "ThreadActivity/DeleteMember" | "ThreadActivity/MemberLeft" => {
            let names = names(content);
            (!names.is_empty()).then(|| format!("{} left the chat.", names.join(", ")))
        }
        "ThreadActivity/TopicUpdate" => {
            let topic = content.split("<value>").nth(1)?.split('<').next()?;
            Some(format!("Chat renamed to {}.", html::decode(topic)))
        }
        _ => None,
    }
}

/// Milliseconds since the epoch of an ISO 8601 time from the API.
pub fn parse_time(text: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|time| time.timestamp_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_message_with_reactions_and_edits() {
        let value = json!({
            "id": "1753562030403", "clientmessageid": "1753562029826", "messagetype": "RichText/Html",
            "content": "<p>Hola <b>mundo</b></p>",
            "from": "https://msgapi.teams.live.com/v1/users/ME/contacts/8:borja.rocha",
            "imdisplayname": "Borja", "composetime": "2025-07-26T20:33:50.3990000Z",
            "properties": {"edittime": "1753562099999", "emotions": [{"key": "like", "users": [{"mri": "8:victor"}]}]}
        });
        let message = Message::from_json(&value).expect("a message");
        assert_eq!(message.from, "8:borja.rocha");
        assert_eq!(message.time, 1_753_562_030_399);
        assert_eq!(message.edited, Some(1_753_562_099_999));
        assert_eq!(message.reactions, [Reaction { key: "like".into(), users: vec!["8:victor".into()] }]);
        assert!(matches!(&message.body, Body::Rich(blocks) if blocks.len() == 1));
    }

    #[test]
    fn calls_typing_and_deletions() {
        let call = json!({"id": "1", "messagetype": "Event/Call", "content": "<ended/><partlist><part><duration>3611</duration></part></partlist>", "composetime": "2026-01-01T00:00:00Z"});
        let message = Message::from_json(&call).expect("a call");
        assert_eq!(message.body, Body::Call(Call { ended: true, duration: Some(3611) }));
        assert_eq!(Call { ended: true, duration: Some(3611) }.summary(true), "Meeting ended: 1h 11s");
        assert!(Message::from_json(&json!({"messagetype": "Control/Typing"})).is_none());
        let deleted = json!({"id": "2", "messagetype": "RichText/Html", "content": "", "properties": {"deletetime": "1797699181085"}});
        assert_eq!(Message::from_json(&deleted).expect("deleted").body, Body::Deleted);
        let joined = json!({"id": "3", "messagetype": "ThreadActivity/MemberJoined", "conversationid": "19:meeting_x@thread.v2",
            "content": "{\"members\":[{\"id\":\"8:guest:985f\",\"friendlyname\":\"victor\"}]}"});
        assert_eq!(
            Message::from_json(&joined).expect("joined").body,
            Body::Event("victor (Guest) was invited to the meeting.".into())
        );
    }

    #[test]
    fn reaction_keys_become_emoji() {
        assert_eq!(reaction_emoji("like"), "👍");
        assert_eq!(reaction_emoji("1f600_grinningface"), "😀");
        // Picked emoji get Teams' keys, which read back as the same emoji.
        assert_eq!(reaction_key("❤️"), "heart");
        assert_eq!(reaction_key("😀"), "1f600_grinningface");
        assert_eq!(reaction_emoji(&reaction_key("🎉")), "🎉");
        assert_eq!(duration_label(26), "26s");
        assert_eq!(duration_label(4046), "1h 7m 26s");
    }
}
