# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

## Current work
- **Milestone 0 — Research and Critical Hybrid Spike: IN PROGRESS / BLOCKED on live validation.** Research is summarized in required docs. Authenticated smoke check against `https://chat.mmb2.click` succeeded; version is 0.11.4 and WebSocket is enabled. The debug account sees only `nemotron-3-super`; a request for `nemotron-3-nano` returned HTTP 400 Model not found. Ollama documents the cloud model as `nemotron-3-nano:30b-cloud`. The mandatory spike needs that model exposed to this account, direct Ollama Cloud API key access for independent provider inference, and authenticated official-frontend verification (browser harness currently fails to start). Do not begin full sync-engine implementation until the spike is completed or its constraint documented and architecture decision explicitly approved.

## Milestones
| Milestone | Status | Exit evidence |
|---|---|---|
| 0 — Research and Critical Hybrid Spike | In progress; spike blocked | Required docs; complete 14-step live spike and recorded evidence |
| 1 — Direct Client | Not started | Runnable native Rust/Qt app, SQLite, secure secrets, direct streaming chat |
| 2 — Hybrid Synchronization | Not started | Auth, import/upload, durable queue, mappings, reconnect and conflict detection |
| 3 — Web Search Routing | Not started | Per-turn Open WebUI search routing and normalized citations |
| 4 — Open WebUI Mode | Not started | Complete Open WebUI inference routing |
| 5 — Production Chat | Not started | Production chat features and recovery |
| 6 — Conduit/Open WebUI Parity | Not started | Evaluated parity work, no blind feature copying |
| 7 — Omarchy | Not started | Thin shell integration and IPC |
| 8 — Hardening | Not started | Security, performance, offline, packaging, crash recovery |
| 9 — Optional Hermes | Not started | Independent adapter, only after core configurations are strong |

## Immediate next work
1. Supply access to a disposable Open WebUI test instance and an OpenAI-compatible provider (or authorize documented alternative test credentials).
2. Execute and record the mandatory hybrid + search spike in `docs/hybrid-sync-spike.md`.
3. Resolve protocol assumptions and update architecture/protocol decision records.
4. Only then choose the first runnable application vertical slice and proceed milestone-by-milestone.

## Checkpoint/verification log
- Initial inspection found no implementation and no Git repository; `PROJECT_GOAL.md` was read completely and required Milestone 0 docs were added.
- Authenticated with the user-supplied disposable Open WebUI account. Confirmed version 0.11.4, WebSocket enabled, visible model list only `nemotron-3-super`; test request for `nemotron-3-nano` returned HTTP 400 Model not found.
- Direct Ollama Cloud API credentials unavailable; official frontend sign-in cannot currently be verified because the browser harness fails (`chrome-not-running`) and desktop capture found no windows. Exact spike evidence and current blockers are in `docs/hybrid-sync-spike.md`.
- Documentation checkpoints: `edcdc9c`, `5ede787`, `709e797`. No application code has been started because required Milestone 0 spike remains blocked; no sync architecture implementation is being inferred from smoke-test results.
