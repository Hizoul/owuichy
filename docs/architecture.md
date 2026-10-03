# Architecture

**Status:** Milestone 0 protocol/data feasibility and API/local-tree evidence are verified. After the final mixed-route writes, the user refreshed the same official chat and confirmed the latest direct reply rendered; the source-card appearance was not separately reported. Milestone 1 Direct Client is verified complete (2026-10-03), and Milestone 2 is now in progress. Scope is governed by `../PROJECT_GOAL.md`.

## Product boundary
Native Linux Rust core and Qt Quick/QML presentation. Direct inference is the normal path. SQLite is primary local persistence. Open WebUI is an optional sync target and the delegated capability execution path when explicitly requested. It is not a mandatory intermediary for ordinary hybrid inference. No browser UI, local tool runtime, or locally implemented Open WebUI capabilities.

## Responsibility and dependency direction
- `conversation-model`: provider-independent conversation tree, content blocks, IDs, route and sync policy.
- `storage`: SQLite repository, migrations, local transaction boundaries and durable outbox.
- `inference`: route selection and provider abstractions; routing decisions are explicit, not hidden in HTTP clients.
- `provider-openai`: OpenAI-compatible discovery/completion/stream protocols and explicit capability metadata.
- `openwebui-protocol`: Open WebUI-specific REST, streaming/event, auth and version-compatibility behavior.
- `sync-engine`: durable retries, remote mappings, reconciliation/conflict detection; no inference ownership.
- `app-core`: orchestration and local-state interface exposed to UI.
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
Use rusqlite 0.37 for the local repository. Disk reopen, branched-message round trips, idempotent message upserts, active-leaf persistence, and recent-conversation listing are tested. Provider profiles store a `CredentialId` reference only. Credentials use keyring 3.6.3 with `linux-native-sync-persistent` and `crypto-rust`; a synthetic credential was stored/read/deleted against the active Secret Service. No plaintext credential fallback or SQLite key field exists.

## Milestone 1 implementation checkpoint
The direct-only app is a runnable Rust workspace with Qt/QML conversation list and transcript, provider setup/model discovery, direct OpenAI-compatible streaming, and local persistence. The UI and provider path require no Open WebUI instance. Open WebUI sync/search are not implemented in this milestone. The final M0 UI refresh confirmed the latest direct reply; search source-card rendering was not separately reported and remains a Milestone 3 UI check.

[^cxxqt]: See [ADR-0003](decisions/0003-cxx-qt-app-shell.md) for the cited official documentation and the live environment probe.

## Storage/security choices to validate
SQLite via rusqlite or SQLx remains open pending first vertical-slice needs. Linux Secret Service via a maintained Rust D-Bus binding is the target; test availability/failure behavior when no unlocked service exists. Never fall back to plaintext credentials.

## Milestone 0 result and remaining architecture work
The mandatory live spike passed against Open WebUI 0.11.4 and Ollama Cloud. Direct generation, local persistence, remote chat creation/update/readback, an official-UI visibility check (user-confirmed on the exact chat), UI-originated continuation and pull, direct-after-sync inference, server-side Web Search, source normalization, and final local/remote tree consistency are recorded in `hybrid-sync-spike.md`. In the tested deployment, search results were encoded in `message.output` function-call records; the separate `message.sources` list was empty. The protocol adapter now parses the correlated `search_web` output into local `Source` values.

This validates feasibility, not verified production synchronization. The production REST client and credential-backed instance profile support auth/capability discovery, whole-tree import/export, instance-scoped local/remote mappings, and create/update followed by exact GET readback; local mock-server and Secret Service integration tests exercise those paths. Live-instance readback, durable outbox, conflict/retry/reconnect handling, and native sync status remain incomplete. The final M0 mixed-route state was re-read through authenticated API and SQLite; after those writes, the user refreshed the official chat and confirmed the latest direct reply was visible. Search source-card rendering was not separately confirmed.

## Sources (consulted 2026-10-03)
- Open WebUI API endpoints: https://docs.openwebui.com/reference/api-endpoints
- Open WebUI backend-controlled flow: https://docs.openwebui.com/reference/api-flow
- Open WebUI import/export and tree schema: https://docs.openwebui.com/features/chat-conversations/data-controls/import-export
- Conduit repository/README (behavioral reference only): https://github.com/cogwheel0/conduit
- CXX-Qt build docs: https://kdab.github.io/cxx-qt/book/getting-started/4-cargo-executable.html
- Ollama OpenAI compatibility: https://docs.ollama.com/api/openai-compatibility
- OpenAI streaming: https://developers.openai.com/api/docs/guides/streaming-responses
- Omarchy shell/plugin docs: https://github.com/omacom/omarchy/blob/quattro/shell/README.md
- Rust Secret Service crate: https://crates.io/crates/secret-service
