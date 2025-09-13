# Repository Guidelines

## Project Structure & Module Organization
- Root Go module: `github.com/finb/bark-server/v2` (Go 1.23+).
- Server entrypoint: `main.go`; HTTP routing in `router.go` and `route_*.go`.
- Packages: `apns/` (APNs client, cert handling), `database/` (bbolt/MySQL backends).
- Deployment: `deploy/` (Dockerfile, docker-compose, Helm chart, service files).
- Docs: `docs/` (e.g., `API_V2.md`).
- Tests: `*_test.go` at root (e.g., `push_test.go`).

## Build, Test, and Development Commands
- Build (local): `go build -trimpath -o dist/bark-server .`
- Run (local): `go run . --addr :8080 --data ./bark-data`
- Test all: `go test ./... -v`  | with coverage: `go test ./... -cover`
- Cross-compile (via Task): `task linux_amd64` or simply `task` for all targets (see `Taskfile.yaml`).
- Docker (local): `docker build -t finab/bark-server -f deploy/Dockerfile .`
- Compose: `docker compose -f deploy/docker-compose.yaml up -d`

## Coding Style & Naming Conventions
- Use `go fmt ./...` and `go vet ./...` before committing.
- Tabs for indentation; line length ~120; keep imports grouped (std, third-party, internal).
- Files: HTTP routes follow `route_<area>.go` (e.g., `route_push.go`).
- Package naming: short, lower-case (`apns`, `database`). Exported symbols use Go’s `CamelCase`.

## Testing Guidelines
- Framework: standard `testing` package. Name files `*_test.go` and tests `TestXxx(t *testing.T)`.
- Add table-driven tests for new handlers and DB methods; keep tests hermetic (no network).
- Run `go test ./... -race` locally when touching concurrency or DB code.

## Commit & Pull Request Guidelines
- Commits: concise, imperative. Prefer Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`).
- PRs: include summary, rationale, and testing notes; link related issues. If APIs change, update `docs/API_V2.md` and examples.
- CI builds multi-arch images on tags; avoid force-pushing to tagged branches.

## Security & Configuration Tips
- Data path defaults to `/data`; override with `--data`.
- Use MySQL with `-dsn user:pass@tcp(host)/bark`; avoid committing secrets or `.p8` keys—mount them at runtime.
