// Corresponds to Go: apns/apns.go (Push and payload handling)
use anyhow::{Context, Result};
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct ApnsConfig {
    pub team_id: String,
    pub key_id: String,
    pub topic: String,
    pub private_key_pem: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PushMessage {
    pub id: Option<String>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub body: Option<String>,
    pub sound: Option<String>,
    pub ext: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct Claims<'a> {
    iss: &'a str,
    iat: usize,
}

#[derive(Debug, Serialize, Default)]
struct ApsAlert<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtitle: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
}

#[derive(Debug, Serialize, Default)]
struct Aps<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    alert: Option<ApsAlert<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    badge: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'a str>,
    #[serde(rename = "mutable-content", skip_serializing_if = "Option::is_none")]
    mutable_content: Option<i32>,
    #[serde(rename = "content-available", skip_serializing_if = "Option::is_none")]
    content_available: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_id: Option<&'a str>,
}

#[derive(Debug, Serialize, Default)]
struct Payload<'a> {
    aps: Aps<'a>,
    #[serde(flatten)]
    ext: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct ApnsErrorBody {
    reason: Option<String>,
}

pub struct ApnsResult {
    pub status: u16,
    pub reason: Option<String>,
}

// Helpers for unit testing logic against Go behavior
pub(crate) fn is_delete(msg: &PushMessage) -> bool {
    msg.ext.get("delete").and_then(|v| {
        v.as_str()
            .or_else(|| v.as_i64().map(|n| if n == 1 { "1" } else { "0" }))
    }) == Some("1")
}

pub(crate) fn is_empty_alert(msg: &PushMessage) -> bool {
    msg.title.as_deref().unwrap_or("").is_empty()
        && msg.subtitle.as_deref().unwrap_or("").is_empty()
        && msg.body.as_deref().unwrap_or("").is_empty()
}

pub(crate) fn lowercased_stringified_ext(ext: &serde_json::Map<String, serde_json::Value>) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for (k, v) in ext.iter() {
        let key = k.to_lowercase();
        let val = match v {
            serde_json::Value::String(s) => serde_json::Value::String(s.clone()),
            _ => serde_json::Value::String(v.to_string()),
        };
        out.insert(key, val);
    }
    out
}

pub async fn send(cfg: &ApnsConfig, device_token: &str, msg: &PushMessage) -> Result<ApnsResult> {
    // Build ES256 JWT with team_id as iss, key_id as kid
    let header = Header {
        alg: Algorithm::ES256,
        kid: Some(cfg.key_id.clone()),
        ..Default::default()
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as usize;
    let claims = Claims {
        iss: cfg.team_id.as_str(),
        iat: now,
    };
    let key = EncodingKey::from_ec_pem(cfg.private_key_pem.as_bytes())
        .context("invalid APNs private key")?;
    let jwt = encode(&header, &claims, &key).context("failed to encode APNs JWT")?;

    // Determine push type and build payload
    let delete_flag = is_delete(msg);
    let empty_alert = is_empty_alert(msg);
    // Follow Go behavior: background only for delete; empty alerts become a visible alert with default body
    let background = delete_flag;

    let mut aps = Aps::default();
    if background {
        aps.content_available = Some(1);
    } else {
        let body = if empty_alert {
            Some("Empty Message")
        } else {
            msg.body.as_deref()
        };
        let alert = ApsAlert {
            title: msg.title.as_deref(),
            subtitle: msg.subtitle.as_deref(),
            body,
        };
        aps.alert = Some(alert);
        aps.sound = msg.sound.as_deref();
        aps.mutable_content = Some(1);
        aps.category = Some("myNotificationCategory");
        if let Some(serde_json::Value::String(group)) = msg.ext.get("group") {
            aps.thread_id = Some(group);
        }
    }

    let payload = Payload { aps, ext: lowercased_stringified_ext(&msg.ext) };

    // APNs endpoint
    let url = format!("https://api.push.apple.com/3/device/{}", device_token);
    let client = Client::builder()
        .http2_keep_alive_timeout(Duration::from_secs(30))
        .build()?;
    let push_type = if background { "background" } else { "alert" };
    let mut req = client
        .post(&url)
        .header("authorization", format!("bearer {}", jwt))
        .header("apns-topic", &cfg.topic)
        .header("apns-push-type", push_type)
        .json(&payload);
    if let Some(id) = msg.id.as_deref() {
        req = req.header("apns-collapse-id", id);
    }
    let expiration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::from_secs(0))
        + Duration::from_secs(24 * 60 * 60);
    req = req.header("apns-expiration", expiration.as_secs().to_string());
    let resp = req.send().await?;

    let status = resp.status();
    let reason = if status != StatusCode::OK {
        let body: Option<ApnsErrorBody> = resp.json().await.ok();
        body.and_then(|b| b.reason)
    } else {
        None
    };
    Ok(ApnsResult {
        status: status.as_u16(),
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_delete_and_empty() {
        let mut msg = PushMessage { id: None, title: None, subtitle: None, body: None, sound: None, ext: serde_json::Map::new() };
        assert!(is_empty_alert(&msg));
        msg.ext.insert("delete".into(), serde_json::json!(1));
        assert!(is_delete(&msg));
        msg.ext.insert("delete".into(), serde_json::json!("0"));
        assert!(!is_delete(&msg));
    }

    #[test]
    fn test_lowercase_and_stringify_ext() {
        let mut m = serde_json::Map::new();
        m.insert("Group".into(), serde_json::json!("A"));
        m.insert("Count".into(), serde_json::json!(42));
        let out = lowercased_stringified_ext(&m);
        assert_eq!(out.get("group").unwrap(), &serde_json::json!("A"));
        assert_eq!(out.get("count").unwrap(), &serde_json::json!("42"));
    }
}
