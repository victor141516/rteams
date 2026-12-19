//! Trouter, Teams' push socket: a Socket.IO 0.9 connection that delivers
//! the chat service's notifications (new and edited messages, chat
//! updates, typing) as HTTP requests to acknowledge.
//!
//! The web client's way in: open `v4/c`, authenticate with the Skype
//! token, then register the socket's address with the edge registrar so
//! the chat service knows where to deliver.

use std::io::Read as _;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::Message as Frame;

use super::CLIENT_VERSION;
use super::api::Client;

const CONNECT_URL: &str = "wss://go.trouter.teams.microsoft.com/v4/c";
/// Where personal accounts register for notifications (work accounts:
/// Teams' own registrar).
const PERSONAL_REGISTRAR: &str = "https://edge.skype.com/registrar/prod/v2/registrations";
const WORK_REGISTRAR: &str = "https://teams.microsoft.com/registrar/prod/V2/registrations";

/// What the socket delivers.
#[derive(Debug)]
pub enum Push {
    Connected,
    /// The socket dropped, or reported lost notifications: what arrived
    /// meanwhile has to be fetched.
    Resync,
    /// A new message (`update` false) or a changed one, as the chat
    /// service writes messages.
    Message { resource: Value, update: bool },
    /// A chat's properties changed (its read mark, its newest message).
    Conversation(Value),
}

/// Keeps a Trouter connection up for as long as the receiver listens,
/// reconnecting with a growing pause after failures.
pub async fn run(client: Client, tx: UnboundedSender<Push>) {
    let mut pause = Duration::from_secs(2);
    loop {
        let started = Instant::now();
        let result = session(&client, &tx).await;
        if tx.is_closed() {
            return;
        }
        match result {
            Ok(()) => log::info!("trouter: closed, reconnecting"),
            Err(error) => log::warn!("trouter: {error:#}"),
        }
        if tx.send(Push::Resync).is_err() {
            return;
        }
        if started.elapsed() > Duration::from_secs(60) {
            pause = Duration::from_secs(2);
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(120));
    }
}

async fn session(client: &Client, tx: &UnboundedSender<Push>) -> Result<()> {
    let session = client.session().await?;
    let epid = uuid::Uuid::new_v4().to_string();
    let tc = json!({"cv": "2026.47.01.1", "ua": "SkypeSpaces", "hr": "", "v": CLIENT_VERSION}).to_string();
    let url = format!(
        "{CONNECT_URL}?tc={}&timeout=40&epid={epid}&ccid=&dom={}&cor_id={}&con_num={}_0",
        encode_query(&tc),
        client.kind.origin().trim_start_matches("https://"),
        uuid::Uuid::new_v4(),
        chrono::Utc::now().timestamp_millis()
    );
    let (socket, _) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .context("connecting")?;
    let (mut sink, mut stream) = socket.split();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(30));
    heartbeat.tick().await;
    let mut pings = 0u64;
    let mut expires = Instant::now() + Duration::from_secs(12 * 3600);

    loop {
        let frame = tokio::select! {
            frame = stream.next() => frame,
            _ = heartbeat.tick() => {
                if Instant::now() > expires {
                    return Ok(());
                }
                pings += 1;
                sink.send(Frame::text(format!("5:{pings}+::{{\"name\":\"ping\"}}"))).await?;
                continue;
            }
        };
        let text = match frame {
            Some(Ok(Frame::Text(text))) => text.to_string(),
            Some(Ok(Frame::Close(_))) | None => return Ok(()),
            Some(Ok(_)) => continue,
            Some(Err(error)) => return Err(error.into()),
        };
        if text == "1::" {
            let auth = json!({"name": "user.authenticate", "args": [{"headers": {"X-Skypetoken": session.skype_token.value}}]});
            sink.send(Frame::text(format!("5:::{auth}"))).await?;
            continue;
        }
        if text.starts_with("2::") {
            sink.send(Frame::text("2::")).await?;
            continue;
        }
        if text.starts_with("0::") {
            bail!("the server asked to disconnect");
        }
        if let Some(payload) = text.strip_prefix("3:::") {
            let envelope: Value = serde_json::from_str(payload).unwrap_or_default();
            if let Some(id) = envelope["id"].as_i64() {
                let ack = json!({"id": id, "status": 200, "headers": {}, "body": ""});
                sink.send(Frame::text(format!("3:::{ack}"))).await?;
            }
            for push in notifications(&envelope) {
                if tx.send(push).is_err() {
                    return Ok(());
                }
            }
            continue;
        }
        if let Some(rest) = text.strip_prefix("5:") {
            // `5:<id>[+]::<event>`: a `+` asks for an acknowledgement.
            let (id, event) = rest.split_once("::").unwrap_or((rest, ""));
            if let Some(id) = id.strip_suffix('+') {
                sink.send(Frame::text(format!("6:::{id}"))).await?;
            }
            let event: Value = serde_json::from_str(event).unwrap_or_default();
            match event["name"].as_str().unwrap_or_default() {
                "trouter.connected" => {
                    let info = &event["args"][0];
                    let surl = info["surl"].as_str().context("no surl")?.to_owned();
                    if let Some(ttl) = info["ttl"].as_str().and_then(|ttl| ttl.parse::<u64>().ok()) {
                        expires = Instant::now() + Duration::from_secs(ttl.saturating_sub(300).max(600));
                    }
                    register(client, &surl).await?;
                    if tx.send(Push::Connected).is_err() {
                        return Ok(());
                    }
                }
                "trouter.message_loss" => {
                    let processed = json!({"name": "trouter.processed_message_loss", "args": event["args"]});
                    pings += 1;
                    sink.send(Frame::text(format!("5:{pings}+::{processed}"))).await?;
                    if tx.send(Push::Resync).is_err() {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }
}

/// Tells the edge registrar to deliver this account's chat notifications
/// to the socket at `surl`, as the web client's worker registers.
async fn register(client: &Client, surl: &str) -> Result<()> {
    let session = client.session().await?;
    let (registrar, templates): (&str, &[(&str, Option<&str>)]) = match client.kind {
        crate::auth::Kind::Personal => (
            PERSONAL_REGISTRAR,
            &[("TeamsCDLWebWorker_2.6", Some("TFL")), ("TeamsCDLWebWorker_2.3", None)],
        ),
        crate::auth::Kind::Work => (WORK_REGISTRAR, &[("TeamsCDLWebWorker_1.9", None)]),
    };
    for &(template, product) in templates {
        let mut description = json!({
            "appId": "TeamsCDLWebWorker",
            "aesKey": "",
            "languageId": "en-US",
            "platform": "edge",
            "templateKey": template,
            "platformUIVersion": CLIENT_VERSION,
        });
        if let Some(product) = product {
            description["productContext"] = json!(product);
        }
        let body = json!({
            "clientDescription": description,
            "registrationId": uuid::Uuid::new_v4().to_string(),
            "nodeId": "",
            "transports": {"TROUTER": [{"context": "", "path": surl, "ttl": 86400}]},
        });
        let response = client
            .http
            .post(registrar)
            .header("x-skypetoken", &session.skype_token.value)
            .header("authentication", format!("skypetoken={}", session.skype_token.value))
            .json(&body)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(anyhow!("registrar answered {}", response.status()));
        }
    }
    Ok(())
}

/// The chat notifications inside a delivered request.
fn notifications(envelope: &Value) -> Vec<Push> {
    let gzip = envelope["headers"]
        .as_object()
        .is_some_and(|headers| {
            headers.iter().any(|(key, value)| {
                key.eq_ignore_ascii_case("X-Microsoft-Skype-Content-Encoding") && value.as_str() == Some("gzip")
            })
        });
    let body = match &envelope["body"] {
        Value::String(text) if gzip => gunzip(text).unwrap_or_default(),
        Value::String(text) => text.clone(),
        Value::Null => return Vec::new(),
        other => other.to_string(),
    };
    let Ok(payload) = serde_json::from_str::<Value>(&body) else {
        return Vec::new();
    };
    unpack(&payload)
}

fn unpack(payload: &Value) -> Vec<Push> {
    // Compressed payloads nest the real one.
    if let Some(cp) = payload["cp"].as_str().and_then(gunzip)
        && let Ok(inner) = serde_json::from_str::<Value>(&cp)
    {
        return unpack(&inner);
    }
    if let Some(gp) = payload["gp"]
        .as_str()
        .and_then(|gp| base64::engine::general_purpose::STANDARD.decode(gp).ok())
        && let Ok(inner) = serde_json::from_slice::<Value>(&gp)
    {
        return unpack(&inner);
    }
    if let Some(events) = payload["eventMessages"].as_array() {
        return events.iter().filter_map(event).collect();
    }
    event(payload).into_iter().collect()
}

fn event(value: &Value) -> Option<Push> {
    let resource = value["resource"].clone();
    match value["resourceType"].as_str()? {
        "NewMessage" => Some(Push::Message { resource, update: false }),
        "MessageUpdate" => Some(Push::Message { resource, update: true }),
        "ConversationUpdate" => Some(Push::Conversation(resource)),
        _ => None,
    }
}

fn gunzip(text: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
    let mut out = String::new();
    flate2::read::GzDecoder::new(bytes.as_slice())
        .read_to_string(&mut out)
        .ok()?;
    Some(out)
}

fn encode_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_delivered_messages() {
        let body = json!({
            "time": "2026-12-19T16:53:01.1004013Z", "type": "EventMessage", "resourceType": "NewMessage",
            "resource": {"id": "1797699181085", "messagetype": "RichText/Html", "content": "<p>hola</p>", "conversationLink": "https://notifications.skype.net/v1/users/ME/conversations/48:notes"}
        });
        let envelope = json!({"id": 7, "method": "POST", "url": "/v4/f/x/messaging", "headers": {}, "body": body.to_string()});
        let pushes = notifications(&envelope);
        assert!(matches!(&pushes[..], [Push::Message { update: false, resource }] if resource["id"] == "1797699181085"));
    }

    #[test]
    fn reads_gzipped_bodies() {
        use std::io::Write as _;
        let inner = json!({"resourceType": "ConversationUpdate", "resource": {"id": "19:x@thread.v2"}}).to_string();
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(inner.as_bytes()).expect("gzip");
        let encoded = base64::engine::general_purpose::STANDARD.encode(encoder.finish().expect("gzip"));
        let envelope = json!({"id": 1, "headers": {"X-Microsoft-Skype-Content-Encoding": "gzip"}, "body": encoded});
        assert!(matches!(&notifications(&envelope)[..], [Push::Conversation(resource)] if resource["id"] == "19:x@thread.v2"));
    }
}
