# Port Plan: Bark Server → Rust

## Context & Goals
- Source (Go): Fiber HTTP server that accepts push requests, maps `device_key` → APNs `device_token`, and sends APNs notifications using token-based auth (ES256). Storage is BoltDB (default) or MySQL; routes include `/register`, `/push`, `/ping`, `/healthz`, `/info`.
- Target (Rust): Maintain API parity and behavior, with clean modules and testable components.

## High-Level Architecture (Rust)
- HTTP: axum + hyper (Tokio). Middlewares for logging, CORS, optional basic auth.
- Storage: trait `Database { count_all, get_token(key), save_token(key, token) }` with:
  - sled (default, file-based KV) at `--data /data`.
  - sqlx (optional `sqlite` feature) using a local SQLite file.
- APNs Client: reqwest (HTTP/2 + rustls). APNs token (JWT, ES256) built via `jsonwebtoken`; cache and rotate every ~50 minutes.
- Config/CLI: clap; env-compatible flags mirroring Go (`--addr`, `--url-prefix`, `--data`, `--dsn`, `--user`, `--password`, etc.).
- Types: serde models for requests/responses; shared `CommonResp`.

## Module Layout
- `src/main.rs`: CLI, server bootstrap, router wiring.
- `src/routes/`: `register.rs`, `push.rs`, `misc.rs`, `auth.rs`.
- `src/apns/`: `client.rs` (HTTP/2 push), `jwt.rs` (ES256 signer), `payload.rs`.
- `src/db/`: `mod.rs` (trait), `sled.rs`, `sqlite.rs` (feature `sqlite`).
- `src/config.rs`: options + env.
- `src/types.rs`: request/response DTOs.
- `src/util.rs`: helpers.

## Feature Parity Targets
- V2 JSON API (`POST /push`), and V1-compatible URL/FORM paths.
- Registration flow: POST `/register` returns `device_key` (generate on first registration), supports legacy fields.
- Push flow: resolve `device_key` → token, build APNs payload, send; handle `410`/`BadDeviceToken` by clearing mapping.
- Health/info endpoints. Optional Basic Auth (except `/ping`, `/register`, `/healthz`).

## APNs Specifics
- Host: Production (`api.push.apple.com`). Headers: `apns-topic: me.fin.bark`, `apns-push-type: alert|background`, `apns-expiration`.
- Auth: ES256 JWT: header `alg=ES256, kid=<KeyID>`; claims `{ iss: <TeamID>, iat: <now> }`; sign with `.p8` private key.
- Config: load KeyID/TeamID/topic/private key from env/flags; do not embed secrets in code.

## Phased Plan
1. Scaffold (done): axum server, endpoints stubs, response schema.
2. DB layer: implement `sled` backend; add trait and wire to handlers.
3. Routes parity: `/register` logic and V1/V2 push parameter parsing.
4. DB: implement SQLite backend via `sqlx` (feature `sqlite`) and wire via `--sqlite-path`.
5. APNs client: JWT signer + HTTP/2 push; map ext params; background vs alert push type.
6. Config & auth: clap options, basic auth middleware, URL prefix.
7. Batch push & concurrency: implement `device_keys` push with bounded concurrency.
8. Tests: unit tests (db, payload), integration tests (routes). Optional E2E APNs behind `apns-live` feature.
9. Packaging: Dockerfile, CI job, docs.

## Notes & Risks
- Strict payload/size limits (4KB); mirror Go logic for empty alerts and sound suffix.
- HTTP/2 and TLS: ensure ALPN h2 with rustls; handle status codes and reasons.
- Backward-compat paths must not shadow V2 routes; add ordering/tests.
