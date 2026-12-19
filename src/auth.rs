//! Signing in with a personal Microsoft account, as Teams' own native
//! clients do: the OAuth device code flow against the consumers tenant with
//! the Teams (personal) client id, then refresh tokens for each service and
//! the Skype token the chat service takes.
//!
//! Only the refresh token is kept, in `account.json` in the config folder.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Microsoft Teams (personal), the client id of Teams' own native apps.
const CLIENT_ID: &str = "8ec6bc83-69c8-4392-8f08-b3c986009232";
const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const AUTHZ_URL: &str = "https://teams.live.com/api/auth/v1.0/authz/consumer";

/// The scope the device code is asked for.
const SIGN_IN_SCOPE: &str = "service::api.fl.teams.microsoft.com::MBI_SSL openid profile offline_access";
/// The token `authz/consumer` exchanges for a Skype token.
pub const SKYPE_SCOPE: &str = "service::api.fl.spaces.skype.com::MBI_SSL openid profile offline_access";
/// Teams' middle tier: profiles and the pictures' cookie.
pub const MIDDLE_TIER_SCOPE: &str = "https://mtsvc.fl.teams.microsoft.com/teams.mt.readwrite openid profile offline_access";

pub const USER_AGENT: &str = concat!("rteams/", env!("CARGO_PKG_VERSION"));

/// The signed-in account, as saved between launches.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub refresh_token: String,
    /// The Microsoft account's sign-in name (an email or phone number).
    #[serde(default)]
    pub sign_in_name: String,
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
    interval: Duration,
    pub expires: Instant,
}

pub async fn start_device_code(http: &reqwest::Client) -> Result<DeviceCode> {
    let body: Value = http
        .post(DEVICE_CODE_URL)
        .form(&[("client_id", CLIENT_ID), ("scope", SIGN_IN_SCOPE)])
        .send()
        .await?
        .json()
        .await?;
    let field = |name: &str| body[name].as_str().map(str::to_owned).ok_or_else(|| oauth_error(&body));
    Ok(DeviceCode {
        user_code: field("user_code")?,
        verification_uri: field("verification_uri")?,
        device_code: field("device_code")?,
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
            .post(TOKEN_URL)
            .form(&[
                ("client_id", CLIENT_ID),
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

/// Exchanges the refresh token for an access token to `scope`. Microsoft
/// may rotate the refresh token: the new one replaces it in `account`.
pub async fn access_token(http: &reqwest::Client, account: &mut Account, scope: &str) -> Result<Token> {
    let body: Value = http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", CLIENT_ID),
            ("grant_type", "refresh_token"),
            ("refresh_token", account.refresh_token.as_str()),
            ("scope", scope),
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
}

pub async fn session(http: &reqwest::Client, skype_access: &Token) -> Result<Session> {
    let response = http
        .post(AUTHZ_URL)
        .bearer_auth(&skype_access.value)
        .header("ms-teams-authz-type", "ExplicitLogin")
        .json(&serde_json::json!({}))
        .send()
        .await?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    if !status.is_success() {
        bail!("authz {status}: {}", body["status"]["text"].as_str().unwrap_or_default());
    }
    let skype = &body["skypeToken"];
    let regions = &body["regionGtms"];
    let url = |name: &str, fallback: &str| {
        regions[name]
            .as_str()
            .unwrap_or(fallback)
            .trim_end_matches('/')
            .to_owned()
    };
    Ok(Session {
        skype_token: Token {
            value: skype["skypetoken"].as_str().context("no Skype token")?.to_owned(),
            expires: Instant::now() + Duration::from_secs(skype["expiresIn"].as_u64().unwrap_or(86_000)),
        },
        skype_id: skype["skypeid"].as_str().unwrap_or_default().to_owned(),
        sign_in_name: skype["signinname"].as_str().unwrap_or_default().to_owned(),
        chat_service: url("chatServiceAfd", "https://teams.live.com/api/chatsvc/consumer"),
        middle_tier: url("middleTier", "https://teams.live.com/api/mt"),
    })
}
