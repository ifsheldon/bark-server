use anyhow::Result;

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

pub async fn send(_cfg: &ApnsConfig, _device_token: &str, _msg: &PushMessage) -> Result<()> {
    // TODO: Build JWT (ES256), construct APNs request (HTTP/2), map push type and payload.
    // Use reqwest with rustls + h2, set apns-topic, apns-push-type, and expiration headers.
    todo!("APNs client not implemented yet")
}
