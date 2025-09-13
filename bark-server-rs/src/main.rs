use axum::http::StatusCode;
use axum::{
    extract::{Query, State},
    routing::{get, post},
    Json, Router,
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod apns;
mod db;
#[cfg(not(feature = "sqlite"))]
use db::sleddb::SledDb;
#[cfg(feature = "sqlite")]
use db::sqlitedb::SqliteDb;
use db::DynDb;

#[derive(Parser, Debug, Clone)]
#[command(
    name = "bark-server-rs",
    version,
    about = "Rust port of Bark push server"
)]
struct Cli {
    /// Server listen address
    #[arg(long, env = "BARK_SERVER_ADDRESS", default_value = "0.0.0.0:8080")]
    addr: String,

    /// URL prefix (e.g., /)
    #[arg(long, env = "BARK_SERVER_URL_PREFIX", default_value = "/")]
    url_prefix: String,

    /// Data directory for KV store (sled)
    #[arg(long, env = "BARK_SERVER_DATA_DIR", default_value = "/data")]
    data: String,

    /// SQLite file path. If set, enables sqlx/sqlite (future feature)
    #[arg(long, env = "BARK_SERVER_SQLITE_PATH")]
    sqlite_path: Option<String>,

    /// Optional basic auth user
    #[arg(long, env = "BARK_SERVER_BASIC_AUTH_USER")]
    user: Option<String>,

    /// Optional basic auth password
    #[arg(long, env = "BARK_SERVER_BASIC_AUTH_PASSWORD")]
    password: Option<String>,

    /// APNs Team ID
    #[arg(long, env = "BARK_APNS_TEAM_ID")]
    apns_team_id: Option<String>,
    /// APNs Key ID
    #[arg(long, env = "BARK_APNS_KEY_ID")]
    apns_key_id: Option<String>,
    /// APNs Topic (bundle id), e.g., me.fin.bark
    #[arg(long, env = "BARK_APNS_TOPIC")]
    apns_topic: Option<String>,
    /// APNs private key file (.p8 PEM)
    #[arg(long, env = "BARK_APNS_PRIVATE_KEY_FILE")]
    apns_private_key_file: Option<String>,
}

#[derive(Debug, Serialize)]
struct CommonResp<T = serde_json::Value> {
    code: i32,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    timestamp: i64,
}

impl<T> CommonResp<T> {
    fn success(data: Option<T>) -> Self {
        Self {
            code: 200,
            message: "success".into(),
            data,
            timestamp: time::OffsetDateTime::now_utc().unix_timestamp(),
        }
    }
    fn failed(code: i32, msg: impl Into<String>) -> Self {
        Self {
            code,
            message: msg.into(),
            data: None,
            timestamp: time::OffsetDateTime::now_utc().unix_timestamp(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct RegisterReq {
    device_key: Option<String>,
    device_token: Option<String>,
    // legacy compatibility
    key: Option<String>,
    devicetoken: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct PushReq {
    device_key: Option<String>,
    device_keys: Option<Vec<String>>, // batch
    title: Option<String>,
    subtitle: Option<String>,
    body: Option<String>,
    sound: Option<String>,
    #[serde(flatten)]
    ext: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone)]
struct AppState {
    db: DynDb,
    apns: apns::ApnsConfig,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let cli = Cli::parse();

    // initialize storage (sqlite if path provided & feature enabled, else sled)
    tracing::info!(addr=%cli.addr, data=%cli.data, "Starting bark-server-rs");

    #[cfg(feature = "sqlite")]
    let db: DynDb = if let Some(p) = cli.sqlite_path.as_ref() {
        let path = std::path::Path::new(p);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        Arc::new(SqliteDb::open(path).await?)
    } else {
        let path = std::path::Path::new(&cli.data).join("bark_sled");
        std::fs::create_dir_all(&path).ok();
        Arc::new(SledDb::open(&path)?)
    };

    #[cfg(not(feature = "sqlite"))]
    let db: DynDb = {
        let path = std::path::Path::new(&cli.data).join("bark_sled");
        std::fs::create_dir_all(&path).ok();
        Arc::new(SledDb::open(&path)?)
    };

    let apns_cfg = if let (Some(team), Some(kid), Some(topic), Some(pkf)) = (
        cli.apns_team_id.clone(),
        cli.apns_key_id.clone(),
        cli.apns_topic.clone(),
        cli.apns_private_key_file.clone(),
    ) {
        let pem = std::fs::read_to_string(pkf)?;
        apns::ApnsConfig {
            team_id: team,
            key_id: kid,
            topic,
            private_key_pem: pem,
        }
    } else {
        apns::ApnsConfig::default()
    };

    let state = AppState { db, apns: apns_cfg };

    let core = Router::new()
        .route("/", get(|| async { "ok" }))
        .route(
            "/ping",
            get(|| async { Json(CommonResp::<serde_json::Value>::success(None)) }),
        )
        .route("/healthz", get(|| async { "ok" }))
        .route("/info", get(info_handler))
        .route("/register", post(register_handler))
        .route("/push", post(push_handler))
        .with_state(state);

    let app = if cli.url_prefix == "/" {
        core
    } else {
        Router::new().nest(&cli.url_prefix, core)
    };

    let addr: SocketAddr = cli.addr.parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::{Body, to_bytes}, http::Request};
    use tempfile::TempDir;
    use tower::ServiceExt;

    fn test_router_with_tmpdb() -> Router {
        let dir = TempDir::new().unwrap();
        let db = Arc::new(SledDb::open(dir.path()).unwrap()) as DynDb;
        let state = AppState { db, apns: apns::ApnsConfig::default() };
        Router::new().route("/register", post(register_handler)).with_state(state)
    }

    #[tokio::test]
    async fn test_register_endpoint() {
        let app = test_router_with_tmpdb();
        let req = Request::builder()
            .method("POST")
            .uri("/register")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"device_token":"tok-xyz"}"#))
            .unwrap();

        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v.get("code").unwrap(), 200);
        let data = v.get("data").unwrap();
        assert!(!data.get("device_key").unwrap().as_str().unwrap().is_empty());
    }
}

async fn info_handler(State(state): State<AppState>) -> Json<serde_json::Value> {
    let devices = state.db.count_all().await.unwrap_or(0);
    Json(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "build": "dev",
        "arch": format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
        "commit": "",
        "devices": devices
    }))
}

// Corresponds to Go: route_register.go -> doRegister
async fn register_handler(
    State(state): State<AppState>,
    Json(req): Json<RegisterReq>,
) -> (StatusCode, Json<CommonResp<serde_json::Value>>) {
    let token = req.device_token.or(req.devicetoken);
    if token.as_deref().unwrap_or("").is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(CommonResp::failed(400, "device token is empty")),
        );
    }
    // persist key->token, generate key if missing
    let device_key = match state
        .db
        .save_device_token_by_key(
            req.device_key.or(req.key).as_deref(),
            token.as_deref().unwrap(),
        )
        .await
    {
        Ok(k) => k,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(CommonResp::failed(
                    500,
                    format!("device registration failed: {}", e),
                )),
            )
        }
    };
    let data = serde_json::json!({
        "key": device_key,
        "device_key": device_key,
        "device_token": token.unwrap(),
    });
    (StatusCode::OK, Json(CommonResp::success(Some(data))))
}

// Corresponds to Go: route_push.go -> routeDoPushV2 and push
async fn push_handler(
    State(state): State<AppState>,
    Query(mut q): Query<HashMap<String, String>>, // merge query into body
    Json(mut req): Json<PushReq>,
) -> (StatusCode, Json<CommonResp<serde_json::Value>>) {
    // Merge query into req for simple fields if missing
    if req.device_key.is_none() {
        req.device_key = q.remove("device_key");
    }
    if req.title.is_none() {
        req.title = q.remove("title");
    }
    if req.subtitle.is_none() {
        req.subtitle = q.remove("subtitle");
    }
    if req.body.is_none() {
        req.body = q.remove("body");
    }
    if req.sound.is_none() {
        req.sound = q.remove("sound");
    }
    // Normalize sound suffix like Go: if provided and doesn't end with .caf, append it
    if let Some(s) = req.sound.as_mut() {
        if !s.ends_with(".caf") {
            s.push_str(".caf");
        }
    }

    // Batch push
    if let Some(keys) = req.device_keys.clone() {
        let mut results = Vec::with_capacity(keys.len());
        for k in keys {
            match state.db.device_token_by_key(&k).await {
                Ok(token) => {
                    let msg = apns::PushMessage {
                        id: req
                            .ext
                            .get("id")
                            .and_then(|v| v.as_str().map(|s| s.to_string())),
                        title: req.title.clone(),
                        subtitle: req.subtitle.clone(),
                        body: req.body.clone(),
                        sound: req.sound.clone(),
                        ext: req.ext.clone(),
                    };
                    let cfg = &state.apns;
                    if cfg.team_id.is_empty()
                        || cfg.key_id.is_empty()
                        || cfg.topic.is_empty()
                        || cfg.private_key_pem.is_empty()
                    {
                        results.push(serde_json::json!({"device_key": k, "code": 500, "message": "APNs is not configured"}));
                    } else {
                        match apns::send(cfg, &token, &msg).await {
                            Ok(res) if res.status == 200 => results.push(serde_json::json!({"device_key": k, "code": 200})),
                            Ok(res) => {
                                if res.status == 410 || (res.status == 400 && res.reason.as_deref() == Some("BadDeviceToken")) {
                                    let _ = state.db.save_device_token_by_key(Some(&k), "").await;
                                }
                                results.push(serde_json::json!({"device_key": k, "code": res.status, "message": res.reason.unwrap_or_else(|| "push failed".to_string())}));
                            }
                            Err(e) => results.push(serde_json::json!({"device_key": k, "code": 500, "message": e.to_string()})),
                        }
                    }
                }
                Err(e) => results.push(
                    serde_json::json!({"device_key": k, "code": 400, "message": e.to_string()}),
                ),
            }
        }
        return (
            StatusCode::OK,
            Json(CommonResp::success(Some(serde_json::json!(results)))),
        );
    }

    // Single push lookup
    let key = match req.device_key {
        Some(k) if !k.is_empty() => k,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(CommonResp::failed(400, "device key is empty")),
            )
        }
    };
    match state.db.device_token_by_key(&key).await {
        Ok(token) => {
            let msg = apns::PushMessage {
                id: req
                    .ext
                    .get("id")
                    .and_then(|v| v.as_str().map(|s| s.to_string())),
                title: req.title,
                subtitle: req.subtitle,
                body: req.body,
                sound: req.sound,
                ext: req.ext,
            };
            let cfg = &state.apns;
            if cfg.team_id.is_empty()
                || cfg.key_id.is_empty()
                || cfg.topic.is_empty()
                || cfg.private_key_pem.is_empty()
            {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(CommonResp::failed(500, "APNs is not configured")),
                );
            }
            match apns::send(cfg, &token, &msg).await {
                Ok(res) if res.status == 200 => (
                    StatusCode::OK,
                    Json(CommonResp::success(None::<serde_json::Value>)),
                ),
                Ok(res) => {
                    if res.status == 410
                        || (res.status == 400 && res.reason.as_deref() == Some("BadDeviceToken"))
                    {
                        let _ = state.db.save_device_token_by_key(Some(&key), "").await;
                    }
                    (
                        StatusCode::from_u16(res.status).unwrap_or(StatusCode::BAD_GATEWAY),
                        Json(CommonResp::failed(
                            res.status as i32,
                            res.reason.unwrap_or_else(|| "push failed".to_string()),
                        )),
                    )
                }
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(CommonResp::failed(500, format!("push failed: {}", e))),
                ),
            }
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(CommonResp::failed(
                400,
                format!("failed to get device token: {}", e),
            )),
        ),
    }
}
