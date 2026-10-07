# Architecture

**Status:** Historical M0–M6 feature evidence is retained, but synchronization/content/recovery/UX release gates remain open. Preflight divergence detection, mapped-update metadata preservation and semantic readback are API/local-verified (2026-10-07); the GET-to-POST race is explicitly Won't fix. M7 compositor acceptance and M8 release hardening/packaging remain open. Scope is governed by `../PROJECT_GOAL.md` and its approved setup-default clarification.

## Product boundary
Native Linux Rust core and Qt Quick/QML presentation. Direct inference is the normal path. SQLite is primary local persistence. Open WebUI is an optional sync target and the delegated capability execution path when explicitly requested. It is not a mandatory intermediary for ordinary hybrid inference. No browser UI, local tool runtime, or locally implemented Open WebUI capabilities.

Approved setup default: with Open WebUI configured, new chats select Open WebUI inference, Synced policy and Search when available; without it, Direct and Local Only. Explicit Direct/Hybrid routing remains independent of the setup default, and Search never permanently changes an explicitly Direct conversation.

## Responsibility and dependency direction
- `conversation-model`: provider-independent conversation tree, content blocks, IDs, route and sync policy.
- `storage`: SQLite repository, migrations, local transaction boundaries, and the durable per-backend sync outbox.
- `app-core`: orchestration, direct/Open WebUI route selection, remote mappings/import/export, transient retry policy, conflict classification, and one-item async queue processing. Provider adapters own transport, not route choice.
- `provider-openai`: OpenAI-compatible discovery/completion/stream protocols and explicit capability metadata.
- `openwebui-protocol`: Open WebUI-specific REST, streaming/event, auth and version-compatibility behavior.
- `app/qml`: Qt Quick presentation only; no network/storage policy.
- `platform-linux`, `secret-storage`, `ipc`, and thin `omarchy-plugin`: platform boundaries. Credentials must not enter plain config or SQLite.

Higher layers depend on capabilities and canonical types rather than Open WebUI version strings or provider names. Protocol wire models stay in protocol/provider crates.

## Core invariants
1. Inference route and persistence/sync policy are orthogonal and explicit per conversation/turn.
2. A hybrid ordinary turn routes directly; a search-enabled turn routes through Open WebUI; the following ordinary turn routes directly again.
3. Persist user input locally before network dispatch; stream and persist assistant output incrementally; enqueue sync without blocking inference.
4. Local IDs do not depend on remote IDs. Remote mappings are namespaced by backend instance and apply to conversations and messages.
5. Message parent/child relationships and active branch survive all adapters; never flatten the canonical tree.
6. Local-only and temporary conversations are never uploaded.
7. Remote content is untrusted and is never executed.

## Proposed turn path
`QML -> app-core -> local repository (SQLite)`; inference independently goes through an explicit direct-provider or Open WebUI route. A durable sync worker reads/writes the repository and communicates with Open WebUI. UI renders cached local state without waiting on either remote service.

## Qt / Rust choice
CXX-Qt 0.10.0 is accepted for the native shell (see ADR-0003). The Rust binary embeds Qt Quick/QML, exposes a thin QObject bridge, and uses `CxxQtThread` to queue worker results onto the Qt event loop. The headless QML smoke test creates and lists a conversation, saves a provider profile, discovers models, and streams a mock direct response into SQLite. The build uses `QMAKE=/usr/bin/qmake6` per process and does not modify system configuration. `cxx` 1.0.176 and `cxx-gen` 0.7.176 are pinned to the matching CXX-Qt 0.10 ABI used by the tested Cargo example. Host-only warnings remain from Qt headers under GCC 16 and the configured Gold linker; no Rust lint warnings remain.

## Direct provider and turn path (Milestone 1)

`provider-openai` resolves `/models` and `/chat/completions` relative to the configured OpenAI-compatible base URL. The completion request is streamed; SSE content/reasoning deltas and `[DONE]` are parsed incrementally. The provider adapter serializes only the active canonical branch and does not send local IDs. Model configuration is stored in SQLite with a `CredentialId` reference; the key itself is loaded from Secret Service. Provider/network work runs on a worker thread, and QML receives updates through `CxxQtThread`. User messages are persisted before dispatch; once the provider accepts the streaming request, an assistant placeholder is persisted and each delta updates that single row, keeping token-time database work bounded.

## Storage/security (Milestone 1)
Use rusqlite 0.37 for the local repository. Disk reopen, branched-message round trips, idempotent message upserts, active-leaf persistence, remote-ID mapping migrations, queue lease/retry transitions, and atomic conversation+outbox transactions are tested. Provider profiles store a `CredentialId` reference only. Credentials use keyring 3.6.3 with `linux-native-sync-persistent` and `crypto-rust`; a synthetic credential was stored/read/deleted against the active Secret Service. No plaintext credential fallback or SQLite key field exists.

## Milestone 1 implementation checkpoint
The direct-only app is a runnable Rust workspace with Qt/QML conversation list and transcript, provider setup/model discovery, direct OpenAI-compatible streaming, and local persistence. The UI and provider path require no Open WebUI instance. Open WebUI sync/search are not implemented in this milestone. The final M0 UI refresh confirmed the latest direct reply; search source-card rendering was not separately reported and remains a Milestone 3 UI check.

[^cxxqt]: See [ADR-0003](decisions/0003-cxx-qt-app-shell.md) for the cited official documentation and the live environment probe.

## Current storage/security boundaries (Milestones 1–2)
SQLite via rusqlite 0.37 and Linux Secret Service via keyring 3.6.3 are implemented and tested. The outbox uses expiring processing leases, per-object generations, capped exponential retry scheduling, and Conflict/Error terminal states. Conversations default to Local Only; only explicitly Synced conversations bound to an instance can enter the queue. The Qt bridge loads saved instances at startup and runs one background queue worker per configured instance; workers process due items and poll again after five seconds when idle or after an error. This polling resumes eligible work after connectivity returns; undocumented WebSocket events are not used for correctness. Temporary conversations live in process memory and are absent from SQLite/outbox; conversion from a persistent conversation is confirmed in the UI, and any pre-existing remote copy is left untouched. Conflict recovery can explicitly detach stale instance-scoped mappings and enqueue a new remote copy while preserving local history. Direct inference remains independent of sync workers. Credentials never fall back to plaintext.

## Milestone 0 result and remaining architecture work
The mandatory live spike passed against Open WebUI 0.11.4 and Ollama Cloud. Direct generation, local persistence, remote chat creation/update/readback, an official-UI visibility check (user-confirmed on the exact chat), UI-originated continuation and pull, direct-after-sync inference, server-side Web Search, source normalization, and final local/remote tree consistency are recorded in `hybrid-sync-spike.md`. In the tested deployment, search results were encoded in `message.output` function-call records; the separate `message.sources` list was empty. The protocol adapter now parses the correlated `search_web` output into local `Source` values.

The M2 production sync path was previously live-verified for import and disposable-chat create/readback. The repository persists a per-instance raw remote-chat snapshot and observation time on import and validated readback. Before an update to an existing mapped chat, app-core fetches the remote object and structurally compares its decoded JSON with the saved base; observed divergence becomes Conflict without POST, while an unchanged base permits a best-effort POST followed by readback and base refresh. Existing-chat synchronization and Open WebUI inference turns are enabled. The API has no verified conditional-write contract, so an edit after the preflight GET can still be overwritten; the user explicitly accepted this residual race as **Won't fix**. Do not claim atomic conflict safety.

The protocol adapter now overlays canonical title/content/tree changes on that exact instance's saved snapshot for mapped updates, preserving opaque nested chat/history/message metadata and original rich source records. It omits outer server-owned fields (folder/pin/tag/meta/etc.) rather than defaulting or replaying them. Metadata persists in the scoped snapshot even without a native management UI; a different instance cannot inherit it. The model list is retained, with newly selected models appended. Existing local provider/route metadata and missing-wire model provenance survive import; `done:false` survives re-export. Reasoning interoperability is in progress: the v0.11.4 middleware stores reasoning in typed `output` items, and the protocol adapter now converts their `output_text` content to canonical `Reasoning` blocks and serializes it for mapped updates and subsequent Open WebUI completion context. Local tests and a disposable server readback pass; real reasoning-generation continuation plus user-visible native/official rendering acceptance remain open.

Before importing upload readback or advancing the base, the protocol validates exact chat/message identities, serialized content, roles/timestamps/models/completion flags, sources/output, all parent/child links, active tip and preserved nested/outer metadata. Unexpected rewrites create Conflict while retaining local data and the previous base. Unique child order, added server fields, observation fields and generated titles from the `New conversation` placeholder are explicit normalization allowances; ordinary explicit titles must match. The full history is authoritative; the legacy flat message projection is not independently validated as another tree. API/local evidence includes reopened-database metadata tests, corruption fixtures, an authorized disposable pinned/tagged/folder chat with both branches and text-attachment readback on v0.11.4, and the full live Search/ordinary/rename/cancellation regression. This does not close reasoning interoperability, ambiguous operations or visual acceptance.

## Milestone 3 — Web Search routing
The composer’s Search checkbox is per-turn, enabled only for a Synced conversation bound to a selected instance that advertises `web_search`. The normal route remains direct; sending a checked turn clears the checkbox, so the next ordinary send routes direct. Before inference, the app queues and reads back the user turn plus a mapped assistant placeholder (`done:false`, selected Open WebUI model metadata) and verifies that placeholder is the server’s active tip. The completion request sends `features.web_search=true`; Open WebUI 0.11.4 returns a JSON task acknowledgement, so the protocol adapter polls `/api/tasks/chat/{chat_id}` and the chat record, emitting incremental content deltas and full replacements when needed. It supports SSE responses as a compatibility fallback. After task completion, the exact remote assistant is re-imported; completed `search_web` outputs and `sources[]` normalize to canonical `ContentBlock::Source` records and display in a separate plain-text Sources section. Local Only/Temporary turns cannot enter this route.

The live disposable-chat acceptance observed multiple incremental deltas with `nemotron-3-nano:30b`, verified source-bearing readback and preserved message identity. Only that probe was sent to DELETE; the target GET returned 401/404, which is recorded as ambiguous rather than conclusive absence.

## Milestone 4 — Open WebUI inference mode
The composer can choose Direct or Open WebUI inference independently of the conversation’s sync policy. Open WebUI mode uses the selected instance model and the same canonical active branch, synced chat mapping, incomplete assistant placeholder, queue/readback preflight, task/SSE stream, and final import as Search; its request explicitly sets `features.web_search=false`. Search remains a one-turn capability override. Both Open WebUI routes are gated on Synced policy and a selected instance so Local Only/Temporary turns cannot be uploaded implicitly. The live disposable test completed Search followed by a normal Open WebUI turn on the same conversation. Configured new-chat defaults follow the approved decision above; Direct remains independently selectable.

Historical feature verification is not blanket release readiness; the current ordered release gates are in `../ROADMAP.md`.

## Milestone 5 — production chat (verified complete, 2026-10-05)
The first production-chat slices render assistant Markdown, fenced code, reasoning, and normalized sources. Rust `pulldown-cmark` converts CommonMark/GFM to HTML; the parser drops raw HTML, strips image destinations while retaining alt text, and preserves only HTTP(S) links. Source titles/snippets/URLs are HTML-escaped before RichText insertion; the QML link handler opens HTTP(S) only. The transcript projects only the active ancestry while SQLite retains all branches. Previous/Next controls select sibling responses and move the active tip to that branch’s deepest descendant; Synced conversations enqueue the updated active tip. Edit & Resubmit appends a revised User message under the original parent, preserving the original branch rather than mutating it. Regenerate creates a sibling assistant under the same User node without duplicating the prompt. Direct-mode Stop interrupts a pending stream read and retains partial persisted output. For Synced Open WebUI turns, Stop uses the owner-scoped `POST /api/tasks/chat/{chat_id}/stop`, then reads the chat task list until empty; it never calls the global task-ID stop endpoint. The v0.11.4 tagged handler and a live disposable-chat test verified this path. Open WebUI task Stop is exposed only after the task starts; if the stop request/readback fails, the local partial row remains and the error is shown.

The attachment slice supports UTF-8 text formats only (`txt`, `md`, `markdown`, `csv`, `json`, `yaml`, `yml`, `toml`): each file is capped at 512 KiB, a message at 8 files / 1 MiB total. QML stages files in process memory per conversation; on Send they become structured `TextAttachment` blocks in SQLite. Direct and Open WebUI prompt serializers include a filename marker plus text; Open WebUI reimport strips that exact suffix and preserves the local structured block. Transcripts show filename/media type, not file contents. Images, binary files, and remote file upload IDs are not implemented.

Turn failures now map to redacted, actionable status guidance rather than echoing remote/provider response bodies. While a request is pending, the composer is disabled without discarding its text; success clears it and resets the one-turn Search toggle, while failure restores the text. If the user node was persisted before failure, the prompt is restored as Edit & Resubmit on that exact branch; earlier failures restore it to the composer. This recovery remains local-first and does not silently replay a possibly accepted remote request.

Tests cover code/security, source/attachment rendering, file validation/staging limits, attachment prompt/export/import round-trips, edit/regenerate branch identity, cancellation interruption, safe actionable errors, and QML smoke. Image/multimodal attachments remain deferred pending reliable capability negotiation and a versioned Open WebUI upload probe.

## Milestone 6 — Conduit/Open WebUI parity evaluation (verified complete)
Parity work is evaluated individually for usefulness, complexity, native UX, maintenance cost, and whether Open WebUI can handle it. Conversation rename is non-destructive, persists locally first, and reuses the existing conversation upsert queue for Synced policy. App-core persistence, native QML smoke, and live queue completion/exact title readback on a disposable Open WebUI chat passed.

Local history search is a native-only, backend-independent feature. SQLite FTS5 indexes conversation titles and human-readable message-block text; triggers keep the indexes in step with inserts, streaming content edits, renames, and deletes. A versioned transaction rebuilds/backfills the index once for existing databases. Search runs off the UI thread, returns title/snippet hits, and does not issue network requests. Temporary conversations are searched from their process-memory map and never added to the SQLite index. The QML smoke searches the streamed mock response and verifies the active local conversation appears in results. Tests cover title/message matches, readable excerpts, index update/delete behavior, persistent search, and Temporary-session privacy.

Native folder/pin/tag management remains deferred; passive preservation during mapped updates is required correctness work and is now API/local-verified. Incoming remote deletion with recoverable local trash is approved release work, not deferred indefinitely. Notes, channels, workspace tools, and local agent runtime remain outside the intentionally focused product boundary.

## Milestone 7 — Omarchy integration (in progress)
The desktop application remains a normal standalone native application. The Omarchy layer is a disposable presentation-only shell plugin, without storage, credentials, network, sync, inference or search logic. App-owned D-Bus exposes `Present`, `Hide`, `Toggle`, `ToggleAt` and `PopOut` on `org.omarchy.OmarchyChat1`; the Qt bridge applies requests on the UI thread. Bar activation opens the full native chat directly in anchored floating mode, with no intermediate panel. Pop out switches the same window to compositor-managed mode without replacing its conversation. D-Bus cold activation and offscreen native smoke are foundations; actual installed bar clicks, anchor placement and Pop out visuals remain pending user confirmation. The metadata/readback slice changes no shell/Hyprland configuration and does not update the installed executable.

## Sources (consulted 2026-10-04)
- Open WebUI API endpoints: https://docs.openwebui.com/reference/api-endpoints
- Open WebUI backend-controlled flow: https://docs.openwebui.com/reference/api-flow
- Open WebUI server-side tool calling: https://docs.openwebui.com/reference/server-side-tool-calling/
- Open WebUI import/export and tree schema: https://docs.openwebui.com/features/chat-conversations/data-controls/import-export
- Conduit repository/README (behavioral reference only): https://github.com/cogwheel0/conduit
- CXX-Qt build docs: https://kdab.github.io/cxx-qt/book/getting-started/4-cargo-executable.html
- Ollama OpenAI compatibility: https://docs.ollama.com/api/openai-compatibility
- OpenAI streaming: https://developers.openai.com/api/docs/guides/streaming-responses
- Omarchy shell/plugin docs: https://github.com/omacom/omarchy/blob/quattro/shell/README.md
- Rust Secret Service crate: https://crates.io/crates/secret-service
