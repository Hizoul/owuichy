# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

## Current work
- **Milestone 0 — Research and Critical Hybrid Spike: IN PROGRESS / BLOCKED on live validation.** The debug account now lists `nemotron-3-nano:30b`; an Open WebUI-mediated non-streaming completion returned HTTP 200 (`OK`), which is not direct inference or proof of sync. The user's `OLLAMA_API_KEY` variable is not inherited by the Hermes tool/login shells, so direct Ollama Cloud inference is still blocked. Browser automation cannot currently attach (`chrome-not-running`); user can manually inspect the official frontend after a chat is uploaded. Do not begin full sync-engine implementation until the spike is completed or its constraint documented and architecture decision explicitly approved.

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
- Authenticated smoke test to `https://chat.mmb2.click` succeeded (Open WebUI 0.11.4). After user configuration, the debug account listed `nemotron-3-nano:30b`; Open WebUI-mediated test completion returned HTTP 200 with `OK`. Direct inference, chat persistence/sync and UI visibility remain untested.
- `OLLAMA_API_KEY` is absent from both the Hermes tool and login-shell environments; user reports it exists in their local environment but it is not inherited here. The direct cloud key must be made available to the tool process before step 1 of the spike. Browser harness fails `chrome-not-running`; user offered to verify the official UI manually when a chat is persisted.
- Documentation checkpoints: `edcdc9c`, `5ede787`, `709e797`, `c131f36`. No application code has been started because the required Milestone 0 spike remains blocked; no sync architecture implementation is being inferred from smoke-test results.
