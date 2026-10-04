# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

## Current work
- **Milestone 0 — Research and Critical Hybrid Spike: VERIFIED COMPLETE (2026-10-03).** Direct inference, sync, search, source normalization, and local/remote tree checks passed. After the final mixed-route writes, the user refreshed the same official chat and confirmed the latest direct reply (`7 + 8 equals 15`) is visible. No browser driver was used.
- **Milestone 1 — Direct Client: VERIFIED COMPLETE (2026-10-03).** The Rust workspace builds a native Qt/QML app with disk-backed SQLite history, Linux Secret Service credentials, OpenAI-compatible model discovery, and direct streaming chat. The headless QML smoke exercises conversation creation, profile persistence, model discovery, and a mock streamed turn end-to-end.
- **Milestone 2 — Hybrid Synchronization: IN PROGRESS.** Authenticated profiles, keyring credentials, capability discovery, production import/export, REST readback, scoped message mappings, and a durable SQLite outbox with retry/backoff and conflict states are implemented. Remaining: explicit sync policy, atomic UI enqueue, scheduled worker/status presentation, and live REST confirmation.

## Milestones
| Milestone | Status | Exit evidence |
|---|---|---|
| 0 — Research and Critical Hybrid Spike | Verified complete (2026-10-03) | Direct/sync/search flow, remote readback, local tree integrity, and user-confirmed final direct reply in official UI; see spike record |
| 1 — Direct Client | Verified (2026-10-03) | `cargo build --workspace --release`; unit/integration tests; clippy; CXX-Qt/QML smoke with local history, keyring-backed config, discovery, and streamed response |
| 2 — Hybrid Synchronization | In progress | Authenticated instance config, capability discovery, import/upload, durable queue, explicit policy, startup workers/status; live-instance verification and remaining policy/UI gates |
| 3 — Web Search Routing | Not started | Per-turn Open WebUI search routing and normalized citations |
| 4 — Open WebUI Mode | Not started | Complete Open WebUI inference routing |
| 5 — Production Chat | Not started | Production chat features and recovery |
| 6 — Conduit/Open WebUI Parity | Not started | Evaluated parity work, no blind feature copying |
| 7 — Omarchy | Not started | Thin shell integration and IPC |
| 8 — Hardening | Not started | Security, performance, offline, packaging, crash recovery |
| 9 — Optional Hermes | Not started | Independent adapter, only after core configurations are strong |

## Milestone 0 verified evidence
- Direct `nemotron-3-nano:30b-cloud` completion returned HTTP 200 without Open WebUI participating; the prototype saved locally and persisted/read back the conversation through Open WebUI chat REST.
- The user confirmed the intended conversation was visible in the official UI and added `new msg`; authenticated API pull brought it into the same local SQLite conversation.
- A later ordinary turn used direct Ollama Cloud and was uploaded to the same remote chat; GET readback matched the direct response.
- Native Web Search ran through authenticated `POST /api/chat/completions` with `stream`, `chat_id`, assistant `id`, `session_id`, and `features.web_search=true`. Open WebUI 0.11.4 stored `search_web` function-call/output records; the `sources` field was empty, but the function output contained JSON `{title, link, snippet}` results. The adapter normalized those results into local `Source` records.
- Final read-only validation found 14 remote and 14 local messages, 10 structured sources in 2 search answers, an active non-empty assistant response, and zero orphan parent links, missing child links, or parent/child mismatches in either tree. The following ordinary turn was direct and the remote readback matched it.
- The user refreshed the official UI after the final mixed-route writes and confirmed the latest direct reply (`7 + 8 equals 15`) rendered in the same target chat; this closes Step 14. No browser-driver interaction was used.

## Immediate next work
1. Verify production import/upload against the configured live Open WebUI API with exact GET readbacks; use a disposable conversation and retain no credential output.
2. Implement or explicitly scope the remaining Temporary-session behavior and conflict-resolution UI before treating policy/status as complete.
3. Keep M2 open until live readback and required UI acceptance are evidenced; then complete sync/search/mode docs and milestone gates before moving to Milestone 3.

## Checkpoint/verification log
- Research baseline commits: `edcdc9c`, `5ede787`, `709e797`, `c131f36`, `9c043bb`.
- Milestone 0 commit: `e751d85`. Rust formatting, all spike tests, and clippy with warnings denied passed. Live direct inference, chat creation/update/readback, UI-originated continuation, local pull, delegated search, source normalization, direct-after-search routing, and final local/remote tree consistency passed. The user refreshed the same official chat after the final writes and confirmed the direct `7 + 8` reply was visible. Secrets remained in ignored `.env` (mode `0600`) and were not emitted.
- Milestone 1 commit: `e425223`. `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo build --workspace --release`, and `bash scripts/smoke-native-app.sh` passed. The smoke uses an in-process debug-only local provider and temporary XDG data; it verified native QML conversation creation, provider-profile persistence, model discovery, direct SSE response, and assistant-row persistence. A separate live Secret Service test stored/read/deleted a synthetic credential. An app-level Ollama Cloud call remains deferred; M0's live direct provider smoke is the external-provider evidence, and M1 is covered by local HTTP fixtures.
- M2 capability checkpoint: `7bbc9ce`. Password/API-key auth, 401-safe errors, config/model capability discovery, Secret Service-backed instance credentials, and SQLite capability readback are covered by protocol/storage tests plus `cargo test -p omarchy-owui-app-core --test openwebui_capabilities -- --ignored` on the unlocked session Secret Service. Full workspace tests, Clippy, release build, formatter, and native QML smoke passed after that checkpoint. No live remote instance was contacted for this slice.
- M2 protocol-adapter checkpoint: `2422fa5`. Production chat export, completion request/response wire adapters, timestamp conversion, active-branch serialization, and direct OpenAI-compatible SSE are in production crates. Workspace tests and Clippy passed at that checkpoint.
- M2 import/upload checkpoint: `37d02a9`. Full-tree import validates parents/cycles/current leaf, preserves instance-scoped conversation/message IDs and safe source/search fields, and rejects remote deletions rather than silently discarding local state. App-core create/update performs exact REST GET readback before persisting reconciled mappings. Storage persists message mappings and migrates existing databases. Verified with workspace tests, Clippy, release build, native QML smoke, and explicit `openwebui_sync -- --ignored` plus capabilities tests against the unlocked Secret Service. The HTTP server was mocked; a fresh live-instance readback remains pending.
- M2 outbox checkpoint: `5d4beb9`. SQLite queue rows are keyed by backend/object/operation; atomic save+enqueue, retry timing, expiring leases, generation/lease fencing, and Pending/Processing/Conflict/Error/Completed states are tested. App-core classifies connection/timeouts and HTTP 408/429/5xx for bounded exponential backoff (503 is integration-tested); remote message disappearance/readback mismatch produces Conflict without deleting local history. Formatter, workspace tests, Clippy, release build, native smoke, and four explicit keyring-backed app-core sync tests passed at that checkpoint. Startup scheduling and status were subsequently added in `274e02e`; live REST confirmation and conflict resolution controls remain pending.
- M2 policy/UI checkpoint: `274e02e`. Conversations default to Local Only; only Synced conversations bound to an instance can be atomically queued. Qt loads saved instances at startup, runs one polling worker per instance, and presents queue state asynchronously without gating direct inference. App-core currently rejects Temporary until session-only persistence exists. Full workspace tests, Clippy, release build, native QML smoke, four keyring-backed sync integration tests, one delayed-readback race test, and policy tests passed. Live-instance readback and conflict-resolution controls remain pending.
- Known limitation: reasoning blocks still return an explicit export error; conflict detection currently covers remote message disappearance, ambiguous message identity, malformed trees, and 409/412 status only.
