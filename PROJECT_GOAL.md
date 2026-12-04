# Project Target

Build a production-quality, native Linux **Open WebUI client** optimized for Omarchy/Hyprland.

Owuichy is a fast, keyboard-first Qt/QML desktop front end for an Open WebUI server that the user already runs or has access to. The server owns inference, models, tools, search and accounts; the client owns presentation, a fast local cache of history, durable synchronization, credential handling and Omarchy integration.

**Scope change (2026-12-04).** Earlier revisions of this document described a "Direct by default, Open WebUI when needed" hybrid client with local/OpenAI-compatible/Ollama inference. That was dropped: plenty of clients already talk to inference endpoints directly, and the code for it (provider profiles, the direct streaming path, route selection) has been removed. The defining principle is now:

**Open WebUI is the backend. The client is native, fast, keyboard-first and Omarchy-native.**

Hermes Desktop is the development agent/environment used to build this project. Hermes itself is not an architectural dependency.

---

# 1. Hard Technical Constraints

The codebase should be overwhelmingly Rust.

Stack:

- Rust for application/core logic
- Qt 6 / Qt Quick with QML for declarative presentation
- cxx-qt for the Rust-Qt bridge
- Tokio, reqwest/rustls for networking
- SQLite (rusqlite) for the local cache
- serde
- D-Bus for Omarchy IPC
- Linux Secret Service/libsecret-compatible credential storage

C++ may be used only where Qt integration or another native dependency genuinely requires it.

Do NOT introduce: Python, Ruby, JavaScript/TypeScript/Node.js, Electron, Flutter/Dart, browser-based UI, webviews as the primary interface, or localhost web applications masquerading as native ones. Do not add interpreted or runtime-heavy technology merely because it simplifies prototyping. Prefer native Rust libraries, and keep the dependency set small: the licence policy in `deny.toml` is fail-closed and bundled notices must stay accurate.

Do not copy Hermes Desktop's Electron/web architecture.

---

# 2. Product Model

Every turn goes through a configured Open WebUI server:

    Native client --> Open WebUI --> configured LLM / tools / search
          |                 |
          +--- SQLite cache <--- synchronization (both directions)

Without a configured server the app starts, shows cached history and explains that a server must be connected in Settings; it cannot send. There is no local inference, no direct provider, and no code path that talks to an LLM endpoint other than through Open WebUI.

## Capability routing

The application is NOT an agent/tool runtime. It must not reimplement web search, RAG, knowledge, skills, MCP execution, memory, code execution, server tools, pipelines or filters. Open WebUI owns them. Web Search is the only capability with dedicated client UI: a per-turn Search toggle, enabled only when the server reports the capability, rendering returned sources/citations. Supporting a protocol event is not the same as implementing its runtime.

## Open WebUI as an application protocol

Open WebUI is more than `/api/chat/completions`. The client models its REST API, authentication (API key or password sign-in), chat records and message trees, the task-based completion lifecycle (task acknowledgement, polling the chat record, task stop), model discovery, capability discovery, search invocation, citations and version differences. Compatibility and version handling live inside the protocol crate; higher layers operate on capabilities, not version strings. Unknown fields on remote chats are preserved on update.

---

# 3. Local Cache and Synchronization

SQLite is a cache and offline reader of the server's history, plus the durable outbox for edits.

- **Remote identity:** local IDs never depend on server IDs. Conversations and messages carry per-instance remote mappings, so more than one server could be supported later even though the UI exposes one.
- **Durable outbox:** a persistent queue with retry/backoff and user-visible states (Synced, Syncing, Pending, Conflict, Error). Transient connectivity problems stay unobtrusive.
- **Bidirectional:** new chats, messages, renames and deletions on the server appear locally; local renames and generated turns upload. Folder/pin/tag metadata is preserved on update even though native management of it is deferred.
- **No blind last-write-wins:** an update first fetches the remote chat and compares it to the saved snapshot; divergence becomes a Conflict instead of an overwrite. (The GET-to-POST race is an accepted, documented limitation because the API has no conditional writes.)
- **Remote deletion** is mirrored into recoverable trash. Deletion is never inferred from an auth failure, network error or incomplete listing, and nothing is purged automatically. Restoring is an explicit action and uploads the chat again as a new remote chat; the alternative is to remove the local copy.
- **Generation recovery:** a turn interrupted by a crash or kill is marked Interrupted, partial output is kept, the remote task status is reconciled, and the prompt is never silently replayed.
- **Lossless content:** reasoning is stored and synchronized separately from the answer; sources, attachments and branches round-trip.
- **Conversations are trees.** Edit & Resubmit and regeneration create branches; the UI navigates them.

## No per-conversation policies

Every conversation belongs to the configured server and syncs. There are no Local Only or Temporary conversations (removed 2026-12-04): a chat that cannot reach the server is still readable from the cache and its edits queue, but there is no mode that keeps a chat off the server. The only conversation without a server attachment is one that has just been created and not yet attached, which is an internal transient state, not a user-facing mode.

## Schema and legacy data

There is one database schema and no migration or compatibility code for older databases or removed features (the project has no deployed users). Schema changes may reset the local cache; the server remains the source of truth, so a reset is recoverable by re-importing.
---

# 4. UX

- Keyboard-first: list/transcript navigation outside editors (Tab, arrows and Vim keys), configurable shortcuts with conflict detection, layered Escape, searchable action palette on `?`. Enter sends, Shift+Enter inserts a newline.
- Maximum chat space: no persistent sidebar; history is a full-screen view; startup opens on an empty draft and the first send creates the conversation.
- Native look: every control follows the live Omarchy theme; no stock Qt controls.
- Rich messages: safe Markdown, boxed and syntax-highlighted code, separate collapsed reasoning, numbered sources, copy/select, incremental history paging with full-text search.
- Rename, delete, text-file attachments and per-turn Search. Image/multimodal attachments are deferred until Open WebUI upload compatibility has been probed.
- Cached state is shown immediately at startup; network and SQLite work never block the UI thread.

---

# 5. Omarchy Integration

Thin and optional. An optional shell plugin and D-Bus activation open the full native window anchored to the bar, with Pop out and return. Theme colors, fonts and control metrics come from the live Omarchy theme and reload when it changes. The app is fully usable standalone, without the plugin, and never changes Hyprland configuration files.

---

# 6. Security

- Credentials (API keys, passwords) live in the Linux Secret Service, never in plaintext config or SQLite.
- Remote and model content is untrusted: Markdown, HTML, URLs, citations, filenames and generated text. Model output is never executed, and Markdown rendering must not become code execution.
- Error messages are actionable and redacted; they do not echo untrusted details.

---

# 7. Performance

Treat performance as a requirement, not a milestone: no blocking network or SQLite on the UI thread, coalesced streaming updates (UI about 33 ms, persistence about 50 ms), targeted message-row writes, paged history, FTS5 search. Packaged/rendered-UI performance measurement is out of scope; the data-layer baseline is in `docs/performance-baseline.md`.

---

# 8. Workspace

- `app/` - Qt/QML application, cxx-qt backend, Markdown and syntax highlighting, Omarchy IPC and theming
- `crates/conversation-model` - canonical conversation tree, content blocks, generation state
- `crates/openwebui-protocol` - Open WebUI client, chat adapter, completion/task streaming
- `crates/storage` - SQLite repository, FTS5 search, sync queue
- `crates/secret-storage` - Secret Service wrapper
- `crates/app-core` - orchestration: sync, reconciliation, generation lifecycle
- `integrations/omarchy-plugin` - optional thin shell plugin
- `spike/` - the original protocol spike, kept as historical evidence

---

# 9. Working Rules

Work autonomously and make reasonable decisions; ask only when scope materially changes, credentials or access are required, user data could be destroyed, or alternatives have major user-visible tradeoffs.

At the end of every milestone: build the whole project, run tests, clippy and rustfmt, inspect warnings, run the relevant integration/native smoke scripts, update the docs and `ROADMAP.md`, record known issues, and commit a working state. Never knowingly leave the main branch broken. Do not generate large scaffolding without a runnable vertical slice.

**Strict scope boundary:** the application is an Open WebUI client, not an agent/tool runtime and not an inference client. When a capability belongs to Open WebUI, route the turn through Open WebUI.
