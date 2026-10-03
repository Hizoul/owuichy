# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

## Current work
- **Milestone 0 — Research and Critical Hybrid Spike: IN PROGRESS / BLOCKED on live validation.** Research notes and architecture/protocol documents are being established. A likely local Open WebUI service responds at `http://127.0.0.1:34807` but `/api/config` returns HTTP 401. No authenticated UI/API session is available through desktop/browser tools. No local Ollama service is listening at the usual port and no direct-provider endpoint/credentials were supplied. The mandatory live spike remains blocked on authorized access. Do not begin full sync-engine implementation until the spike is completed or its constraint documented and architecture decision explicitly approved.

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
- Initial workspace inspection: only `PROJECT_GOAL.md` was present; no source code, tests, roadmap/docs, or Git repository existed.
- Read `PROJECT_GOAL.md` completely (1,363 lines). Researched official Open WebUI API flow/import-export, Conduit behavior, OpenAI-compatible streaming/Ollama compatibility, CXX-Qt, Rust Secret Service, and Omarchy shell/plugin docs. Research is summarized in required docs and sources.
- Live hybrid spike has not run: external endpoints/credentials/official frontend are unavailable. Do not claim completion. No application code or runnable slice was created because this gate precedes substantial architecture; access is the blocker.
- Initialized Git and committed the documentation baseline: `edcdc9c` (`docs: establish milestone 0 research baseline`). Working tree clean after this roadmap update is committed.
