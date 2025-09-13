# Dev Notes: Rust Port Parity

## Parity Checklist
- Register flow: POST /register stores token and returns device_key. (Go: route_register.go → doRegister)
- Push flow: POST /push resolves device_key → token, builds APNs payload, sends via HTTP/2; batch supported. (Go: route_push.go → routeDoPushV2, push)
- APNs auth: ES256 JWT with team_id, key_id, private `.p8` PEM; topic header required. (Go: apns/apns.go)
- Payload rules: empty alert becomes visible alert with body "Empty Message"; delete=1 → background (content-available=1); sound `.caf` suffix normalized; custom keys lowercased and stringified; group → thread-id; category set. (Go behavior mirrored)
- Storage: sled (default) or SQLite (`--sqlite-path`) for device_key→token; clearing on 410/BadDeviceToken.

## Not Implemented by Choice
- V1-compatible URL paths and Basic Auth.

## Configuration
- Server: `--addr`, `--url-prefix`, `--data`, `--sqlite-path`.
- APNs: `--apns-team-id`, `--apns-key-id`, `--apns-topic`, `--apns-private-key-file`.

## Testing Plan
- Unit tests
  - DB adapters (sled): create, fetch, upsert, and invalid token behavior.
  - APNs helpers: delete/empty alert classification; lowercase + stringify ext.
- Integration tests (later)
  - Register then push with APNs disabled → 500, error message.
  - With APNs mocked (future), validate 200 path.
