//! The HTTP side: every call takes the tokens it needs from [`Client`],
//! which renews them from the refresh token before they run out.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::auth::{self, Account, Kind, Service, Session, Token};
use crate::model::{Chat, Message, User};

#[derive(Clone)]
pub struct Client {
    pub http: reqwest::Client,
    /// Which Teams the account is in.
    pub kind: Kind,
    inner: Arc<Mutex<Tokens>>,
}

struct Tokens {
    account: Account,
    session: Option<Session>,
    /// Access tokens to the services that take them.
    access: std::collections::HashMap<Service, Token>,
    /// The Favorites folder and the folders' version, which every change
    /// to them names.
    favorites: Option<(String, i64)>,
}

/// Someone's availability, as Teams' presence service reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Available,
    Busy,
    DoNotDisturb,
    Away,
    Offline,
}

impl Presence {
    fn parse(availability: &str) -> Self {
        match availability {
            "Available" => Self::Available,
            "Busy" | "BusyIdle" | "InACall" | "InAMeeting" => Self::Busy,
            "DoNotDisturb" | "Presenting" | "Focusing" => Self::DoNotDisturb,
            "Away" | "BeRightBack" | "AvailableIdle" => Self::Away,
            _ => Self::Offline,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "Available",
            Self::Busy => "Busy",
            Self::DoNotDisturb => "Do not disturb",
            Self::Away => "Away",
            Self::Offline => "Offline",
        }
    }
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
            kind: account.kind,
            inner: Arc::new(Mutex::new(Tokens {
                account,
                session: None,
                access: std::collections::HashMap::new(),
                favorites: None,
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
        let access = auth::access_token(&self.http, &mut tokens.account, Service::Skype).await?;
        let session = auth::session(&self.http, self.kind, &access).await?;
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

    /// An access token to `service`, renewed when it is about to expire.
    async fn token(&self, service: Service) -> Result<String> {
        let mut tokens = self.inner.lock().await;
        if let Some(token) = tokens.access.get(&service).filter(|t| t.fresh()) {
            return Ok(token.value.clone());
        }
        let token = auth::access_token(&self.http, &mut tokens.account, service).await?;
        let value = token.value.clone();
        tokens.access.insert(service, token);
        Ok(value)
    }

    pub async fn middle_tier_token(&self) -> Result<String> {
        self.token(Service::MiddleTier).await
    }

    /// The headers the chat service aggregator takes: the Skype token and
    /// Teams' product for personal accounts, its own token for work ones.
    async fn aggregator(&self, request: reqwest::RequestBuilder) -> Result<reqwest::RequestBuilder> {
        let session = self.session().await?;
        let request = request.header("x-skypetoken", &session.skype_token.value);
        Ok(match self.kind {
            Kind::Personal => request
                .header("ms-ic3-product", "tfl")
                .header("ms-ic3-additional-product", "Sfl"),
            Kind::Work => request.bearer_auth(self.token(Service::Aggregator).await?),
        })
    }

    /// The chat service aggregator's address for your chats (`/users/me`).
    fn aggregator_url(&self, session: &Session, version: &str) -> String {
        match self.kind {
            Kind::Personal => format!("https://teams.live.com/api/csa/api/{version}/teams/users/me"),
            Kind::Work => format!("{}/api/{version}/teams/users/me", session.aggregator),
        }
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
            .header("authentication", format!("skypetoken={}", session.skype_token.value));
        if self.kind == Kind::Personal {
            request = request
                .header("ms-ic3-product", "tfl")
                .header("ms-ic3-additional-product", "Sfl");
        }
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
        // Work accounts' aggregator answers in its first version.
        let version = if self.kind == Kind::Personal { "v3" } else { "v1" };
        let url = format!(
            "{}?isPrefetch=false&enableMembershipSummary=true",
            self.aggregator_url(&session, version)
        );
        let body: Value = self
            .aggregator(self.http.get(url))
            .await?
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let chats = body["chats"]
            .as_array()
            .map(|chats| chats.iter().filter_map(Chat::from_csa).collect())
            .unwrap_or_default();
        let folders = &body["conversationFolders"];
        let favorite_folder = folders["conversationFolders"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|folder| folder["folderType"] == "Favorites");
        let favorites = favorite_folder
            .into_iter()
            .flat_map(|folder| folder["conversationFolderItems"].as_array().into_iter().flatten())
            .filter_map(|item| item["conversationId"].as_str().map(str::to_owned))
            .collect();
        if let (Some(folder), Some(version)) = (
            favorite_folder.and_then(|folder| folder["id"].as_str()),
            folders["folderHierarchyVersion"].as_i64(),
        ) {
            self.inner.lock().await.favorites = Some((folder.to_owned(), version));
        }
        Ok((chats, favorites))
    }

    /// Adds the chat to Favorites, or with `add` false takes it out.
    pub async fn favorite(&self, chat: &str, add: bool) -> Result<()> {
        if self.inner.lock().await.favorites.is_none() {
            self.chats().await?;
        }
        let (folder, version) = self
            .inner
            .lock()
            .await
            .favorites
            .clone()
            .context("no Favorites folder")?;
        let session = self.session().await?;
        let body = json!({
            "folderHierarchyVersion": version,
            "supportsAdditionalSystemGeneratedFolders": true,
            "supportsSliceItems": false,
            "actions": [{"action": if add { "AddItem" } else { "RemoveItem" }, "folderId": folder, "itemId": chat}],
        });
        let url = format!(
            "{}/conversationFolders?supportsAdditionalSystemGeneratedFolders=true",
            self.aggregator_url(&session, "v1")
        );
        let answer: Value = self
            .aggregator(self.http.post(url))
            .await?
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .unwrap_or_default();
        let mut tokens = self.inner.lock().await;
        match answer["folderHierarchyVersion"].as_i64() {
            Some(version) => tokens.favorites = Some((folder, version)),
            // Read the folders again before the next change.
            None => tokens.favorites = None,
        }
        Ok(())
    }

    /// Hides the chat and the history before `at` (milliseconds), as
    /// Teams' "Hide" does; its next message brings it back.
    pub async fn hide(&self, chat: &str, at: i64) -> Result<()> {
        self.set_property(chat, "unpinnedTime", json!({"unpinnedTime": at})).await?;
        self.set_property(chat, "historyHiddenTime", json!({"historyHiddenTime": at.to_string()}))
            .await
    }

    /// A link's preview from Teams' link preview service.
    pub async fn url_preview(&self, url: &str) -> Result<crate::html::LinkCard> {
        let session = self.session().await?;
        let info: Value = self
            .http
            .get(reqwest::Url::parse_with_params(&format!("{}/v1/url/info", session.link_previews), [("url", url)])?)
            .header(reqwest::header::AUTHORIZATION, format!("skype_token {}", session.skype_token.value))
            .header("x-ms-client-version", super::CLIENT_VERSION)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(crate::html::preview_card(&info))
    }

    /// Mutes the chat (its alerts off), or unmutes it.
    pub async fn mute(&self, chat: &str, muted: bool) -> Result<()> {
        let body = json!({"alerts": if muted { "false" } else { "true" }});
        self.set_property(chat, "alerts", body).await
    }

    /// Marks the chat unread from the message `id` on (`None` takes the
    /// mark away), as Teams' "Mark as unread" does.
    pub async fn bookmark(&self, chat: &str, unread_from: Option<(&str, &str)>) -> Result<()> {
        let now = chrono::Utc::now().timestamp_millis();
        let value = match unread_from {
            Some((id, client_id)) => {
                let before = id.parse::<i64>().map(|id| id - 1).unwrap_or_default();
                format!("{before};{now};{client_id}")
            }
            None => format!("0;{now};0"),
        };
        self.set_property(chat, "consumptionHorizonBookmark", json!({"consumptionHorizonBookmark": value}))
            .await
    }

    async fn set_property(&self, chat: &str, name: &str, body: Value) -> Result<()> {
        self.chat_request(
            reqwest::Method::PUT,
            &format!("/v1/users/ME/conversations/{}/properties?name={name}", encode(chat)),
            Some(body),
        )
        .await
        .map(drop)
    }

    /// The Activity feed: Teams' `48:notifications` stream.
    pub async fn activity(&self) -> Result<Vec<crate::model::Activity>> {
        let page = self
            .chat_request(
                reqwest::Method::GET,
                "/v1/users/ME/conversations/48:notifications/messages?view=msnp24Equivalent|supportsMessageProperties&pageSize=50&startTime=1",
                None,
            )
            .await?;
        Ok(page["messages"]
            .as_array()
            .map(|messages| messages.iter().filter_map(crate::model::Activity::from_json).collect())
            .unwrap_or_default())
    }

    /// Starts a one-on-one chat with `mri` and returns its id. Personal
    /// accounts' one-on-one chats are "sticky": the service gives the same
    /// chat for the same two people every time.
    pub async fn create_chat(&self, me: &str, mri: &str) -> Result<String> {
        let session = self.session().await?;
        // Work accounts ask for a unique roster instead, which personal
        // accounts are refused.
        let properties = match self.kind {
            Kind::Personal => json!({"threadType": "chat", "isStickyThread": "true"}),
            Kind::Work => json!({"threadType": "chat", "chatFilesIndexId": "2", "fixedRoster": "true", "uniquerosterthread": "true"}),
        };
        let body = json!({
            "members": [{"id": me, "role": "Admin"}, {"id": mri, "role": "Admin"}],
            "properties": properties,
        });
        let response = self
            .http
            .post(format!("{}/v1/threads", session.chat_service))
            .header("authentication", format!("skypetoken={}", session.skype_token.value))
            .json(&body)
            .send()
            .await?
            .error_for_status()?;
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        location
            .rsplit('/')
            .next()
            .filter(|id| id.starts_with("19:"))
            .map(str::to_owned)
            .context("the chat service did not say which chat it made")
    }

    /// Uploads an image for the chat to the media service and returns its
    /// object id and address.
    pub async fn upload_image(&self, chat: &str, name: &str, bytes: Vec<u8>) -> Result<(String, String)> {
        let session = self.session().await?;
        let auth = format!("skype_token {}", session.skype_token.value);
        let created: Value = self
            .http
            .post(format!("{}/v1/objects/", session.media))
            .header(reqwest::header::AUTHORIZATION, &auth)
            .header("x-ms-client-version", super::CLIENT_VERSION)
            .header("x-ams-post-sharing-mode", "Attached")
            .json(&json!({
                "type": "pish/image",
                "permissions": {chat: ["read"]},
                "sharingMode": "Attached",
                "filename": name,
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let id = created["id"].as_str().context("no object id")?.to_owned();
        self.http
            .put(format!("{}/v1/objects/{id}/content/imgpsh", session.media))
            .header(reqwest::header::AUTHORIZATION, &auth)
            .header("x-ms-client-version", super::CLIENT_VERSION)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .await?
            .error_for_status()?;
        let url = format!("{}/v1/objects/{id}/views/imgo", session.media);
        Ok((id, url))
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
    pub async fn send(&self, chat: &str, outgoing: &Outgoing, client_id: &str, name: &str) -> Result<String> {
        let mut body = json!({
            "content": outgoing.html,
            "messagetype": "RichText/Html",
            "contenttype": "text",
            "clientmessageid": client_id,
            "imdisplayname": name,
            "properties": {"importance": "", "subject": ""},
        });
        if !outgoing.mentions.is_empty() {
            body["properties"]["mentions"] = json!(outgoing.mentions);
        }
        if !outgoing.objects.is_empty() {
            body["amsreferences"] = json!(outgoing.objects);
        }
        // The first link's preview, if the service answers in time (Teams
        // waits as long).
        if let Some(link) = &outgoing.link
            && let Ok(Ok(card)) = tokio::time::timeout(PREVIEW_WAIT, self.url_preview(link)).await
            && !card.title.is_empty()
        {
            body["properties"]["links"] = json!(crate::html::links_property(&card));
        }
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
        if self.kind == Kind::Work {
            return self.user(&format!("8:{}", session.skype_id)).await;
        }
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

    /// People whose name, email or phone matches `query`.
    pub async fn search_users(&self, query: &str) -> Result<Vec<User>> {
        let session = self.session().await?;
        let token = self.middle_tier_token().await?;
        if self.kind == Kind::Work {
            // The organization's directory: the words go as the body.
            let body: Value = self
                .http
                .post(format!(
                    "{}/beta/users/searchV2?includeDLs=false&includeBots=false&enableGuest=true&source=newChat&skypeTeamsInfo=true",
                    session.middle_tier
                ))
                .bearer_auth(token)
                .header("x-skypetoken", &session.skype_token.value)
                .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(query.to_owned())
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            return Ok(["value", "results", "values"]
                .iter()
                .find_map(|key| body[*key].as_array())
                .into_iter()
                .flatten()
                .filter_map(User::from_profile)
                .collect());
        }
        let body: Value = self
            .http
            .post(format!("{}/beta/users/searchUsers?ggEnabled=true&resultCount=20", session.middle_tier))
            .bearer_auth(token)
            .header("x-skypetoken", &session.skype_token.value)
            .json(&json!({"emails": [], "phones": [], "searchKeyWord": query}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        // Keyed by the words searched.
        Ok(body
            .as_object()
            .into_iter()
            .flat_map(|groups| groups.values())
            .flat_map(|group| group["userProfiles"].as_array().into_iter().flatten())
            .filter_map(User::from_profile)
            .collect())
    }

    /// The availability of each of `mris`.
    pub async fn presence(&self, mris: &[String]) -> Result<Vec<(String, Presence)>> {
        let session = self.session().await?;
        let body: Vec<Value> = mris
            .iter()
            .map(|mri| match self.kind {
                Kind::Personal => json!({"mri": mri, "source": "ups"}),
                Kind::Work => json!({"mri": mri}),
            })
            .collect();
        let request = match self.kind {
            Kind::Personal => self
                .http
                .post("https://teams.live.com/ups/global/v1/presence/getpresence/")
                .bearer_auth(self.middle_tier_token().await?)
                .header("x-ms-client-consumer-type", "teams4life"),
            Kind::Work => self
                .http
                .post("https://presence.teams.microsoft.com/v1/presence/getpresence/")
                .bearer_auth(self.token(Service::Presence).await?)
                .header("x-ms-client-version", super::CLIENT_VERSION),
        };
        let answer: Value = request
            .header("x-skypetoken", &session.skype_token.value)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(answer
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let mri = entry["mri"].as_str()?.to_owned();
                let availability = entry["presence"]["availability"].as_str().unwrap_or("Offline");
                Some((mri, Presence::parse(availability)))
            })
            .collect())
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
            .header("origin", self.kind.origin())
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

/// How long a message waits for its link's preview.
const PREVIEW_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// A message to send: its HTML, the people it mentions (as Teams lists
/// them) and the media objects it shows.
#[derive(Clone, Debug, Default)]
pub struct Outgoing {
    pub html: String,
    pub mentions: String,
    pub objects: Vec<String>,
    /// The link whose preview goes with the message.
    pub link: Option<String>,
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
/// set (`image_uri`), or one with their initials when they have none, on
/// the middle tier at `middle_tier`.
pub fn picture_url(middle_tier: &str, mri: &str, name: &str, image_uri: Option<&str>) -> String {
    let image = image_uri.map(|uri| format!("&imageUri={}", query(uri))).unwrap_or_default();
    format!(
        "{middle_tier}/beta/users/{}/profilepicturev2?displayname={}{image}&size=HR96x96",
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
