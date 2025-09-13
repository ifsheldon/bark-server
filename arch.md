# Architecture Overview

## High-Level Design
- Bark Server is a Go HTTP service (Fiber) that accepts push requests, maps a server-issued `device_key` to an iOS APNs `device token`, and sends notifications to Apple Push Notification service (APNs).
- No inbound messaging from Apple exists; APNs only returns an HTTP response for each push. Delivery to the device is handled by Apple.

## Project Structure
- Entrypoint and routes: `main.go`, `router.go`, `route_*.go` (`route_register.go`, `route_push.go`, `route_misc.go`, `route_auth.go`).
- APNs integration: `apns/` (payload construction, token auth, client pool, TLS CAs).
- Persistence: `database/` with BoltDB (`bbolt.go`, default at `/data/bark.db`), MySQL (`mysql.go`), and an env-backed mode (`envbase.go`).
- Deploy assets: `deploy/` (Dockerfile, docker-compose, Helm chart, service files). Docs in `docs/`.

## Data Model
- Device mapping: `device_key` → `device_token` (APNs). Stored in BoltDB or MySQL. `device_key` is a short UUID returned on registration and used to address a device for pushes.

## Request Flow
1) Register device
   - iOS app obtains APNs `device token` from Apple, then calls `POST /register` with `device_token`.
   - Server stores or updates the mapping and returns `device_key`.
2) Push notification
   - Client calls `POST /push` with `device_key` and payload (V2 JSON API; V1 URL/FORM is also supported).
   - Server resolves `device_key` → `device_token`, builds APNs payload, and sends to APNs.
3) Response and cleanup
   - APNs returns an HTTP status. On `410` or `BadDeviceToken`, the server clears the stored token for that key.

## APNs Integration and “API Keys”
- Outbound only: Server uses `github.com/sideshow/apns2` over HTTP/2 to APNs Production.
- Auth method: token-based (JWT) with an Apple `.p8` private key, Key ID, and Team ID.
  - In this repo: see `apns/apns_certs.go` (private key), and `keyID`, `teamID`, `topic` in `apns/apns.go`.
  - These are Apple credentials for the provider-to-APNs API, not exposed to clients.
- Client-facing “API key”: the `device_key` returned by `/register`. It is how external callers address a specific device via this server; it is not an Apple credential.

## Key Endpoints
- `POST /register` → returns `{ device_key, device_token }`.
- `GET /register/:device_key` → existence check.
- `POST /push` → push to one or many devices (`device_key` or `device_keys`).
- Health: `GET /ping`, `GET /healthz`, `GET /info`.

## Configuration Notes
- Storage: default BoltDB at `/data`; MySQL via `-dsn user:pass@tcp(host)/bark`; serverless env via `BARK_KEY`/`BARK_DEVICE_TOKEN`.
- Auth: optional Basic Auth for routes (except `/ping`, `/register`, `/healthz`).
- Tuning: `--max-apns-client-count` (APNs client pool), `--max-batch-push-count`, timeouts, and URL prefix.

## ASCII Flow Diagram
```
  iOS Bark App                                 Bark Server                         Database               Apple APNs
 (has deviceToken)                              (/register,/push)                (bbolt/MySQL)              (HTTP/2)
       |                                              |                               |                        |
       | 1) POST /register {device_token}            |                               |                        |
       |-------------------------------------------->|                               |                        |
       |                                             | Save device_key->device_token |                        |
       |                                             |------------------------------>|                        |
       |  <----------- 200 {device_key} ------------ |                               |                        |
       |                                              |                               |                        |
       |   (Later)                                   |                               |                        |
 Push Caller                                         |                               |                        |
 (service or user)                                   | 2) POST /push {device_key,...}|                        |
       |-------------------------------------------->|                               |                        |
       |                                             | Lookup device_token           |                        |
       |                                             |------------------------------>|                        |
       |                                             | Build JWT (teamID,keyID,.p8), |                        |
       |                                             | construct payload              |                        |
       |                                             |------------------------------->------------------------>|
       |                                             |             APNs response (200/4xx)                    |
       |                                             |<------------------------------- -----------------------|
       |  <--------------- status -------------------|                               |                        |
       |                                             | On 410/BadDeviceToken: clear mapping                   |
       |                                             |------------------------------>|                        |
```
