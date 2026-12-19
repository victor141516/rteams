//! The HTTP side: every call takes the tokens it needs from [`Client`],
//! which renews them from the refresh token before they run out.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::auth::{self, Account, Session, Token};
use crate::model::{Chat, Message, User};

/// The address Teams' web client calls from; the pictures' cookie is only
/// handed to it.
const ORIGIN: &str = "https://teams.live.com";
const CSA: &str = "https://teams.live.com/api/csa/api/v3/teams/users/me";

#[derive(Clone)]
pub struct Client {
    pub http: reqwest::Client,
    inner: Arc<Mutex<Tokens>>,
}

struct Tokens {
    account: Account,
    session: Option<Session>,
    middle_tier: Option<Token>,
}

/// A page of a chat's history, newest last.
pub struct Page {
    pub messages: Vec<Message>,
    /// The link to the page before, when there is one.
    pub older: Option<String>,
}

impl Client {
    pub fn new(account: Account) -> Self {
        Self {
            http: auth::http(),
            inner: Arc::new(Mutex::new(Tokens {
                account,
                session: None,
                middle_tier: None,
            })),
        }
    }

    /// The account with its refresh token as Microsoft last rotated it.
    pub async fn account(&self) -> Account {
        self.inner.lock().await.account.clone()
    }

    /// The chat service session, renewed when it is about to expire.
    pub async fn session(&self) -> Result<Session> {
        let mut tokens = self.inner.lock().await;
        if let Some(session) = tokens.session.as_ref().filter(|s| s.skype_token.fresh()) {
            return Ok(session.clone());
        }
        let access = auth::access_token(&self.http, &mut tokens.account, auth::SKYPE_SCOPE).await?;
        let session = auth::session(&self.http, &access).await?;
        if tokens.account.sign_in_name.is_empty() {
            tokens.account.sign_in_name = session.sign_in_name.clone();
        }
        tokens.session = Some(session.clone());
        Ok(session)
    }

    /// Forgets the session after the chat service turned it down.
    pub async fn invalidate(&self) {
        self.inner.lock().await.session = None;
    }

    async fn middle_tier_token(&self) -> Result<String> {
        let mut tokens = self.inner.lock().await;
        if let Some(token) = tokens.middle_tier.as_ref().filter(|t| t.fresh()) {
            return Ok(token.value.clone());
        }
        let token = auth::access_token(&self.http, &mut tokens.account, auth::MIDDLE_TIER_SCOPE).await?;
        let value = token.value.clone();
        tokens.middle_tier = Some(token);
        Ok(value)
    }

    // --- The chat service

    async fn chat_request(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
        let session = self.session().await?;
        let url = if path.starts_with("https://") {
            path.to_owned()
        } else {
            format!("{}{path}", session.chat_service)
        };
        let mut request = self
            .http
            .request(method, &url)
            .header("authentication", format!("skypetoken={}", session.skype_token.value))
            .header("ms-ic3-product", "tfl")
            .header("ms-ic3-additional-product", "Sfl");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            self.invalidate().await;
        }
        let text = response.text().await?;
        if !status.is_success() {
            bail!("{status} from {}", path.split('?').next().unwrap_or(path));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Your chats and their folders, from the chat service aggregator.
    pub async fn chats(&self) -> Result<(Vec<Chat>, Vec<String>)> {
        let session = self.session().await?;
        let body: Value = self
            .http
            .get(format!("{CSA}?isPrefetch=false&enableMembershipSummary=true"))
            .header("x-skypetoken", &session.skype_token.value)
            .header("ms-ic3-product", "tfl")
            .header("ms-ic3-additional-product", "Sfl")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let chats = body["chats"]
            .as_array()
            .map(|chats| chats.iter().filter_map(Chat::from_csa).collect())
            .unwrap_or_default();
        let favorites = body["conversationFolders"]["conversationFolders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|folder| folder["folderType"] == "Favorites")
            .flat_map(|folder| folder["conversationFolderItems"].as_array().into_iter().flatten())
            .filter_map(|item| item["conversationId"].as_str().map(str::to_owned))
            .collect();
        Ok((chats, favorites))
    }

    /// The newest messages of a chat, or the page `older` links to.
    pub async fn messages(&self, chat: &str, older: Option<&str>) -> Result<Page> {
        let path = match older {
            Some(link) => link.to_owned(),
            None => format!(
                "/v1/users/ME/conversations/{}/messages?view=msnp24Equivalent|supportsMessageProperties&pageSize=50&startTime=1",
                encode(chat)
            ),
        };
        let body = match self.chat_request(reqwest::Method::GET, &path, None).await {
            Ok(body) => body,
            // A chat with no messages yet (your own, before you write).
            Err(error) if error.to_string().starts_with("404") => {
                return Ok(Page {
                    messages: Vec::new(),
                    older: None,
                });
            }
            Err(error) => return Err(error),
        };
        let mut messages: Vec<Message> = body["messages"]
            .as_array()
            .map(|messages| messages.iter().filter_map(Message::from_json).collect())
            .unwrap_or_default();
        messages.sort_by_key(Message::number);
        // The last page links back to itself; an empty page ends it too.
        let older = body["_metadata"]["backwardLink"]
            .as_str()
            .filter(|link| !link.is_empty() && !messages.is_empty() && Some(*link) != older)
            .map(str::to_owned);
        Ok(Page { messages, older })
    }

    /// Sends an HTML message and returns the id the server gave it.
    pub async fn send(&self, chat: &str, html: &str, client_id: &str, name: &str) -> Result<String> {
        let body = json!({
            "content": html,
            "messagetype": "RichText/Html",
            "contenttype": "text",
            "clientmessageid": client_id,
            "imdisplayname": name,
            "properties": {"importance": "", "subject": ""},
        });
        let answer = self
            .chat_request(
                reqwest::Method::POST,
                &format!("/v1/users/ME/conversations/{}/messages", encode(chat)),
                Some(body),
            )
            .await?;
        answer["OriginalArrivalTime"]
            .as_i64()
            .map(|id| id.to_string())
            .context("the chat service did not say which message it made")
    }

    pub async fn edit(&self, chat: &str, id: &str, html: &str, name: &str) -> Result<()> {
        let body = json!({
            "content": html,
            "messagetype": "RichText/Html",
            "contenttype": "text",
            "imdisplayname": name,
        });
        self.chat_request(
            reqwest::Method::PUT,
            &format!("/v1/users/ME/conversations/{}/messages/{id}", encode(chat)),
            Some(body),
        )
        .await
        .map(drop)
    }

    pub async fn delete(&self, chat: &str, id: &str) -> Result<()> {
        self.chat_request(
            reqwest::Method::DELETE,
            &format!("/v1/users/ME/conversations/{}/messages/{id}", encode(chat)),
            None,
        )
        .await
        .map(drop)
    }

    /// Adds (or with `add` false, takes back) your reaction `key`.
    pub async fn react(&self, chat: &str, id: &str, key: &str, add: bool) -> Result<()> {
        let path = format!(
            "/v1/users/ME/conversations/{}/messages/{id}/properties?name=emotions",
            encode(chat)
        );
        let (method, body) = if add {
            let now = chrono::Utc::now().timestamp_millis();
            (reqwest::Method::PUT, json!({"emotions": {"key": key, "value": now}}))
        } else {
            (reqwest::Method::DELETE, json!({"emotions": {"key": key}}))
        };
        self.chat_request(method, &path, Some(body)).await.map(drop)
    }

    /// Marks the chat read up to the message `id`.
    pub async fn mark_read(&self, chat: &str, id: &str, client_id: &str) -> Result<()> {
        let now = chrono::Utc::now().timestamp_millis();
        let body = json!({"consumptionhorizon": format!("{id};{now};{client_id}")});
        self.chat_request(
            reqwest::Method::PUT,
            &format!("/v1/users/ME/conversations/{}/properties?name=consumptionhorizon", encode(chat)),
            Some(body),
        )
        .await
        .map(drop)
    }

    /// Tells the others you are typing.
    pub async fn typing(&self, chat: &str, name: &str) -> Result<()> {
        let body = json!({
            "content": "",
            "messagetype": "Control/Typing",
            "contenttype": "Application/Message",
            "imdisplayname": name,
        });
        self.chat_request(
            reqwest::Method::POST,
            &format!("/v1/users/ME/conversations/{}/messages", encode(chat)),
            Some(body),
        )
        .await
        .map(drop)
    }

    // --- The middle tier

    /// Your own profile.
    pub async fn my_profile(&self) -> Result<User> {
        let session = self.session().await?;
        let token = self.middle_tier_token().await?;
        let body: Value = self
            .http
            .get(format!("{}/beta/users/me/?skypeTeamsInfo=true", session.middle_tier))
            .bearer_auth(token)
            .header("x-skypetoken", &session.skype_token.value)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let mut user = User::from_profile(&body["value"]).unwrap_or_default();
        if user.mri.is_empty() {
            user.mri = format!("8:{}", session.skype_id);
        }
        Ok(user)
    }

    /// Someone's profile by MRI.
    pub async fn user(&self, mri: &str) -> Result<User> {
        let session = self.session().await?;
        let token = self.middle_tier_token().await?;
        let body: Value = self
            .http
            .get(format!(
                "{}/beta/users/{}/?throwIfNotFound=false&isMailAddress=false&enableGuest=true&skypeTeamsInfo=true",
                session.middle_tier,
                encode(mri)
            ))
            .bearer_auth(token)
            .header("x-skypetoken", &session.skype_token.value)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        User::from_profile(&body["value"]).with_context(|| format!("no profile for {mri}"))
    }

    /// The cookie Teams' pictures (`/api/mt/…/profilepicturev2`) load with.
    pub async fn picture_cookie(&self) -> Result<String> {
        let session = self.session().await?;
        let token = self.middle_tier_token().await?;
        let response = self
            .http
            .post(format!("{}/beta/imageauth/cookie", session.middle_tier))
            .bearer_auth(token)
            .header("x-skypetoken", &session.skype_token.value)
            .header("x-ms-client-type", "web")
            .header("origin", ORIGIN)
            .header("content-type", "application/x-www-form-urlencoded")
            .body("")
            .send()
            .await?
            .error_for_status()?;
        let cookie: Vec<String> = response
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| value.split(';').next())
            .map(str::to_owned)
            .collect();
        if cookie.is_empty() {
            bail!("no picture cookie");
        }
        Ok(cookie.join("; "))
    }
}

/// A path segment: chat ids and MRIs carry `:` and `@`, which the
/// services take as they are, and `#`, `?` and spaces, which they don't.
pub fn encode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'@' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The picture of someone, as Teams' web client asks for it: the one they
/// set (`image_uri`), or one with their initials when they have none.
pub fn picture_url(mri: &str, name: &str, image_uri: Option<&str>) -> String {
    let image = image_uri.map(|uri| format!("&imageUri={}", query(uri))).unwrap_or_default();
    format!(
        "{ORIGIN}/api/mt/beta/users/{}/profilepicturev2?displayname={}{image}&size=HR96x96",
        encode(mri),
        query(name)
    )
}

fn query(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
