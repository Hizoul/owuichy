# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

## Current work
- **Milestone 0 — Protocol/data feasibility: VERIFIED.** Direct inference, sync, search, source normalization, and final local/remote tree checks passed. The user confirmed the official UI showed the intended chat before the final mixed-route writes; the post-write UI was not visually refreshed. Keep that limitation explicit before Milestone 2.
- **Milestone 1 — Direct Client: VERIFIED COMPLETE (2026-10-03).** The Rust workspace builds a native Qt/QML app with disk-backed SQLite history, Linux Secret Service credentials, OpenAI-compatible model discovery, and direct streaming chat. The headless QML smoke exercises conversation creation, profile persistence, model discovery, and a mock streamed turn end-to-end.

## Milestones
| Milestone | Status | Exit evidence |
|---|---|---|
| 0 — Research and Critical Hybrid Spike | Verified for data/protocol; final post-write official-UI visual refresh pending before Milestone 2 | Direct/sync/search flow, remote readback, local tree integrity; see spike record |
| 1 — Direct Client | Verified (2026-10-03) | `cargo build --workspace --release`; unit/integration tests; clippy; CXX-Qt/QML smoke with local history, keyring-backed config, discovery, and streamed response |
| 2 — Hybrid Synchronization | Blocked by M0 Step 14 UI refresh | Before sync-engine work, visually confirm the final mixed-route chat in the official Open WebUI frontend |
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
1. Close the remaining M0 Step 14 acceptance gap: refresh the exact same Open WebUI chat and visually confirm the final mixed-route conversation still renders. API/SQLite readback is recorded, but is not a substitute for this UI check.
2. After that check, begin Milestone 2: authentication/capability discovery, import/upload, ID mappings, durable queue, and reconciliation/conflict foundations.
3. Keep the native app useful with Open WebUI unavailable; continue testing local persistence and direct inference independently from the optional sync path.
4. Do not use the browser driver for routine API/sync checks; use authenticated REST and local SQLite. The one remaining UI acceptance can be confirmed directly in the official frontend.

## Checkpoint/verification log
- Research baseline commits: `edcdc9c`, `5ede787`, `709e797`, `c131f36`, `9c043bb`.
- Milestone 0 commit: `e751d85`. Rust formatting, all spike tests, and clippy with warnings denied passed. Live direct inference, chat creation/update/readback, user-confirmed UI visibility, UI-originated continuation, local pull, delegated search, source normalization, direct-after-search routing, and final local/remote tree consistency passed. Secrets remained in ignored `.env` (mode `0600`) and were not emitted.
- Milestone 1 verification: `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo build --workspace --release`, and `bash scripts/smoke-native-app.sh` passed. The smoke uses an in-process debug-only local provider and temporary XDG data; it verified native QML conversation creation, provider-profile persistence, model discovery, direct SSE response, and assistant-row persistence. A separate live Secret Service test stored/read/deleted a synthetic credential. An app-level Ollama Cloud call remains deferred; M0's live direct provider smoke is the external-provider evidence, and M1 is covered by local HTTP fixtures.
- Known limitation: no production synchronization engine, Open WebUI credentials/capability discovery, or conflict handling exists yet. The final mixed-route Open WebUI view still needs the Step 14 visual confirmation before Milestone 2.
