# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

## Current work
- **Milestone 0 — Research and Critical Hybrid Spike: VERIFIED COMPLETE (2026-10-03).** The live 14-step flow was exercised against Open WebUI 0.11.4 and Ollama Cloud using `nemotron-3-nano`. The direct, sync, search, source-normalization, and final local/remote tree checks are recorded in `docs/hybrid-sync-spike.md`.
- **Next: Milestone 1 — Direct Client.** Begin with environment/toolchain discovery and a runnable Rust/Qt vertical slice. The spike is a protocol probe, not production application architecture.

## Milestones
| Milestone | Status | Exit evidence |
|---|---|---|
| 0 — Research and Critical Hybrid Spike | Complete; evidence in `docs/hybrid-sync-spike.md` | Exact 14-step live flow; API/local tree and source readback |
| 1 — Direct Client | Not started | Runnable native Rust/Qt app, SQLite, secure secrets, direct streaming chat |
| 2 — Hybrid Synchronization | Not started | Auth, import/upload, durable queue, mappings, reconnect and conflict detection |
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
- The official UI was user-confirmed before the final mixed-route writes; the final state was verified through the same chat's authenticated API readback and local SQLite. No browser-driver interaction was used.

## Immediate next work
1. Inspect installed Rust, Qt 6, QML modules, and Rust↔Qt options without changing system configuration.
2. Select a maintainable Rust/Qt integration based on the live environment and official documentation.
3. Build the smallest runnable native vertical slice: app shell, local SQLite repository, and direct-provider streaming path; keep Open WebUI optional.
4. Add secure credential storage using Linux Secret Service/libsecret-compatible facilities; do not reuse `.env` as product credential storage.
5. Update this roadmap and commit each verified working checkpoint.

## Checkpoint/verification log
- Research baseline commits: `edcdc9c`, `5ede787`, `709e797`, `c131f36`, `9c043bb`.
- Milestone 0 probe: Rust formatting, all spike tests, and clippy with warnings denied passed. Live direct inference, chat creation/update/readback, manual UI visibility, user-entered UI continuation, local pull, delegated search, source normalization, direct-after-search routing, and final local/remote tree consistency passed. Secrets remained in ignored `.env` (mode `0600`) and were not emitted.
- Known limitation: the spike uses synchronous Rust HTTP and a prototype SQLite schema. It does not implement the production sync queue, conflict resolution, UI, or secure OS credential storage; those belong to later milestones.
