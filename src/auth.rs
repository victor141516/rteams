//! Signing in as Teams' own native clients do: the OAuth device code flow
//! with the Teams client id (Teams for personal accounts against the
//! consumers tenant, or Teams for work and school against the
//! organizations one), then refresh tokens for each service and the Skype
//! token the chat service takes.
//!
//! Only the refresh token is kept, in `account.json` in the config folder.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const USER_AGENT: &str = concat!("rteams/", env!("CARGO_PKG_VERSION"));

/// Which Teams the account is in: Teams for personal accounts
/// (teams.live.com) or Teams for work and school (teams.microsoft.com).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Personal,
    Work,
}

/// A service an access token is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    /// What the authorization service exchanges for a Skype token.
    Skype,
    /// The middle tier: profiles, people search and the pictures.
    MiddleTier,
    /// The chat service aggregator (the chat list), for work accounts.
    Aggregator,
    /// The presence service, for work accounts.
    Presence,
}

impl Kind {
    /// The client id of Teams' own native apps.
    fn client_id(self) -> &'static str {
        match self {
            Self::Personal => "8ec6bc83-69c8-4392-8f08-b3c986009232",
            Self::Work => "1fec8e78-bce4-4aaf-ab1b-5451cc387264",
        }
    }

    fn authority(self) -> &'static str {
        match self {
            Self::Personal => "https://login.microsoftonline.com/consumers/oauth2/v2.0",
            Self::Work => "https://login.microsoftonline.com/organizations/oauth2/v2.0",
        }
    }

    /// The scope the device code is asked for.
    fn sign_in_scope(self) -> &'static str {
        match self {
            Self::Personal => "service::api.fl.teams.microsoft.com::MBI_SSL openid profile offline_access",
            Self::Work => "https://api.spaces.skype.com/.default openid profile offline_access",
        }
    }

    pub fn scope(self, service: Service) -> &'static str {
        match (self, service) {
            (Self::Personal, Service::Skype) => "service::api.fl.spaces.skype.com::MBI_SSL openid profile offline_access",
            (Self::Personal, _) => "https://mtsvc.fl.teams.microsoft.com/teams.mt.readwrite openid profile offline_access",
            (Self::Work, Service::Skype | Service::MiddleTier) => {
                "https://api.spaces.skype.com/.default openid profile offline_access"
            }
            (Self::Work, Service::Aggregator) => "https://chatsvcagg.teams.microsoft.com/.default openid profile offline_access",
            (Self::Work, Service::Presence) => "https://presence.teams.microsoft.com/.default openid profile offline_access",
        }
    }

    fn authz_url(self) -> &'static str {
        match self {
            Self::Personal => "https://teams.live.com/api/auth/v1.0/authz/consumer",
            Self::Work => "https://teams.microsoft.com/api/authsvc/v1.0/authz",
        }
    }

    /// The address Teams' web client runs at.
    pub fn origin(self) -> &'static str {
        match self {
            Self::Personal => "https://teams.live.com",
            Self::Work => "https://teams.microsoft.com",
        }
    }
}

/// The signed-in account, as saved between launches.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub refresh_token: String,
    /// The Microsoft account's sign-in name (an email or phone number).
    #[serde(default)]
    pub sign_in_name: String,
    #[serde(default)]
    pub kind: Kind,
}

pub fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "victor141516", "rteams")
        .map(|dirs| dirs.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn account_path() -> PathBuf {
    config_dir().join("account.json")
}

pub fn load() -> Option<Account> {
    let bytes = std::fs::read(account_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save(account: &Account) -> Result<()> {
    let path = account_path();
    std::fs::create_dir_all(config_dir())?;
    std::fs::write(&path, serde_json::to_vec_pretty(account)?)?;
    Ok(())
}

pub fn remove() -> Result<()> {
    match std::fs::remove_file(account_path()) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

pub fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(40))
        .build()
        .unwrap_or_default()
}

/// A code to type at `verification_uri` to let rteams in.
#[derive(Clone, Debug)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    device_code: String,
    kind: Kind,
    interval: Duration,
    pub expires: Instant,
}

pub async fn start_device_code(http: &reqwest::Client, kind: Kind) -> Result<DeviceCode> {
    let body: Value = http
        .post(format!("{}/devicecode", kind.authority()))
        .form(&[("client_id", kind.client_id()), ("scope", kind.sign_in_scope())])
        .send()
        .await?
        .json()
        .await?;
    let field = |name: &str| body[name].as_str().map(str::to_owned).ok_or_else(|| oauth_error(&body));
    Ok(DeviceCode {
        user_code: field("user_code")?,
        verification_uri: field("verification_uri")?,
        device_code: field("device_code")?,
        kind,
        interval: Duration::from_secs(body["interval"].as_u64().unwrap_or(5)),
        expires: Instant::now() + Duration::from_secs(body["expires_in"].as_u64().unwrap_or(900)),
    })
}

/// Waits until the person approves the code in the browser, and returns
/// the account.
pub async fn finish_device_code(http: &reqwest::Client, code: &DeviceCode) -> Result<Account> {
    let mut interval = code.interval;
    loop {
        if Instant::now() >= code.expires {
            bail!("The code expired. Ask for a new one.");
        }
        tokio::time::sleep(interval).await;
        let body: Value = http
            .post(format!("{}/token", code.kind.authority()))
            .form(&[
                ("client_id", code.kind.client_id()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", code.device_code.as_str()),
            ])
            .send()
            .await?
            .json()
            .await?;
        match body["error"].as_str() {
            None => {
                let refresh_token = body["refresh_token"]
                    .as_str()
                    .context("the sign-in returned no refresh token")?
                    .to_owned();
                return Ok(Account {
                    refresh_token,
                    sign_in_name: String::new(),
                    kind: code.kind,
                });
            }
            Some("authorization_pending") => {}
            Some("slow_down") => interval += Duration::from_secs(5),
            Some(_) => return Err(oauth_error(&body)),
        }
    }
}

fn oauth_error(body: &Value) -> anyhow::Error {
    let text = body["error_description"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .unwrap_or("unexpected answer from Microsoft");
    anyhow!("{}", text.lines().next().unwrap_or(text))
}

/// An access token and when to stop using it.
#[derive(Clone, Debug)]
pub struct Token {
    pub value: String,
    pub expires: Instant,
}

impl Token {
    /// Whether it still has at least five minutes left.
    pub fn fresh(&self) -> bool {
        self.expires > Instant::now() + Duration::from_secs(300)
    }
}

/// Exchanges the refresh token for an access token to `service`. Microsoft
/// may rotate the refresh token: the new one replaces it in `account`.
pub async fn access_token(http: &reqwest::Client, account: &mut Account, service: Service) -> Result<Token> {
    let body: Value = http
        .post(format!("{}/token", account.kind.authority()))
        .form(&[
            ("client_id", account.kind.client_id()),
            ("grant_type", "refresh_token"),
            ("refresh_token", account.refresh_token.as_str()),
            ("scope", account.kind.scope(service)),
        ])
        .send()
        .await?
        .json()
        .await?;
    if body.get("error").is_some() {
        return Err(anyhow!(SignedOut(oauth_error(&body).to_string())));
    }
    if let Some(rotated) = body["refresh_token"].as_str() {
        account.refresh_token = rotated.to_owned();
    }
    Ok(Token {
        value: body["access_token"]
            .as_str()
            .context("no access token in the answer")?
            .to_owned(),
        expires: Instant::now() + Duration::from_secs(body["expires_in"].as_u64().unwrap_or(3600)),
    })
}

/// The refresh token no longer works: the person has to sign in again.
#[derive(Debug)]
pub struct SignedOut(pub String);

impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "signed out: {}", self.0)
    }
}

impl std::error::Error for SignedOut {}

/// The chat service's token and the regional services' addresses.
#[derive(Clone, Debug)]
pub struct Session {
    pub skype_token: Token,
    pub skype_id: String,
    pub sign_in_name: String,
    /// The chat service, through Teams' front door.
    pub chat_service: String,
    /// The middle tier (profiles, pictures).
    pub middle_tier: String,
    /// The media service images are uploaded to.
    pub media: String,
    /// The link preview service.
    pub link_previews: String,
    /// The chat service aggregator (the chat list) for work accounts.
    pub aggregator: String,
}

pub async fn session(http: &reqwest::Client, kind: Kind, skype_access: &Token) -> Result<Session> {
    let response = http
        .post(kind.authz_url())
        .bearer_auth(&skype_access.value)
        .header("ms-teams-authz-type", "ExplicitLogin")
        .json(&serde_json::json!({}))
        .send()
        .await?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    if !status.is_success() {
        // Work accounts: `{"errorCode": "UserLicenseNotPresentForbidden",
        // "message": "…"}`; personal ones: `{"status": {"text": "…"}}`.
        let reason = body["status"]["text"]
            .as_str()
            .or_else(|| body["message"].as_str())
            .unwrap_or_default();
        bail!("Teams turned the sign-in down ({status}): {reason}");
    }
    // Personal accounts get `skypeToken.skypetoken`, work ones
    // `tokens.skypeToken`.
    let (token, expires_in) = match body["skypeToken"]["skypetoken"].as_str() {
        Some(token) => (token, body["skypeToken"]["expiresIn"].as_u64()),
        None => (
            body["tokens"]["skypeToken"].as_str().context("no Skype token")?,
            body["tokens"]["expiresIn"].as_u64(),
        ),
    };
    let skype_id = match body["skypeToken"]["skypeid"].as_str() {
        Some(id) => id.to_owned(),
        None => token_claim(token, "skypeid").context("no Skype id in the token")?,
    };
    let regions = &body["regionGtms"];
    let url = |names: &[&str], fallback: &str| {
        names
            .iter()
            .find_map(|name| regions[*name].as_str())
            .unwrap_or(fallback)
            .trim_end_matches('/')
            .to_owned()
    };
    let origin = kind.origin();
    Ok(Session {
        skype_token: Token {
            value: token.to_owned(),
            expires: Instant::now() + Duration::from_secs(expires_in.unwrap_or(86_000)),
        },
        skype_id,
        sign_in_name: body["skypeToken"]["signinname"].as_str().unwrap_or_default().to_owned(),
        chat_service: url(&["chatServiceAfd", "chatService"], &format!("{origin}/api/chatsvc/consumer")),
        middle_tier: url(&["middleTier"], &format!("{origin}/api/mt")),
        media: url(&["amsV2", "ams"], "https://experimental-api.asm.skype.com"),
        link_previews: url(&["urlp"], "https://urlp.asm.skype.com"),
        aggregator: url(&["chatServiceAggregator"], "https://chatsvcagg.teams.microsoft.com"),
    })
}

/// A claim of a JSON web token, read without checking its signature (the
/// service that issued it checks it).
fn token_claim(token: &str, claim: &str) -> Option<String> {
    use base64::Engine;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    claims[claim].as_str().map(str::to_owned)
}
