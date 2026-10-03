# Architecture (research baseline)

**Status:** Milestone 0 research baseline, not yet validated by the mandatory live spike. Scope is governed by `../PROJECT_GOAL.md`.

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
CXX-Qt is the leading candidate because its documentation describes Rust-defined QObjects/QML elements and Cargo/CMake builds. Validate installed Qt 6, QML modules, qmake, and Linux buildability before selecting it as a hard dependency. C++ is limited to integration requirements.

## Storage/security choices to validate
SQLite via rusqlite or SQLx remains open pending first vertical-slice needs. Linux Secret Service via a maintained Rust D-Bus binding is the target; test availability/failure behavior when no unlocked service exists. Never fall back to plaintext credentials.

## Major unresolved architecture gate
The required hybrid spike must verify direct generation, server persistence, visibility and continuation in official UI, round-trip synchronization, then one Open WebUI search-routed turn with citations and direct routing afterward. The workspace supplied no Open WebUI endpoint, provider endpoint, credentials, or frontend access, so no live claims are made. Full sync architecture remains provisional until this gate passes.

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
