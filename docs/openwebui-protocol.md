# Open WebUI protocol research notes

**Status:** Research baseline only; exact behavior varies by Open WebUI version/configuration. Verify against the target deployment before freezing typed wire models. Sources consulted 2026-10-03.

## Live instance observation (2026-10-03)

The account now exposes `nemotron-3-nano:30b` (alongside other configured models). A harmless non-streaming Open WebUI completion using that model returned HTTP 200 with `OK`. This confirms server-mediated inference only; it does not prove direct provider access, persistence, sync, or UI rendering. The direct Ollama Cloud key is not present in either the tool shell or login shell, even though the user reports `OLLAMA_API_KEY` exists in their local environment; that environment is not inherited by Hermes tools. Ollama docs identify direct-cloud base URL `https://ollama.com/v1` and the `nemotron-3-nano:30b-cloud` cloud tag; verify the endpoint tag when the key becomes accessible.

## Distinct interfaces

### Chat completion
Current endpoint documentation describes `POST /api/chat/completions`, an OpenAI-compatible chat completion surface for Open WebUI-managed models, with streaming and server-side tool support. It is distinct from direct provider `/v1/chat/completions`. It can process capabilities and Open WebUI-specific request fields; do not treat it as a plain proxy. The documented web API surfaced `features.web_search` in backend-controlled flow material, but the search request/options and citations must be confirmed with the actual target version.

### Persistent chat state
Open WebUI documents `POST /api/v1/chats/new`, `GET /api/v1/chats`, `GET /api/v1/chats/{id}`, and `POST /api/v1/chats/{id}` patterns in its backend-controlled flow. Authenticated API operations require supported credentials (commonly bearer API key/token). Creating/updating persistent UI-visible conversations is separate from merely receiving a completion.

The official import/export schema represents a conversation with `chat.history.currentId` and `chat.history.messages` indexed by message ID. Messages carry `id`, `parentId`, `childrenIds`, role, content, timestamp, optional model and completion metadata. This is a tree; `currentId` selects the active branch tip. Top-level `chat.messages` may serve compatibility roles; treat the history map as authoritative only after validation against supported versions. Import/export is not a live synchronization API: imports generate fresh IDs and repeat imports create duplicates.

### Backend-controlled generation lifecycle
The current official API flow describes caller-generated UUID message IDs; an assistant placeholder is prepared, `POST /api/chat/completions` generates the answer (with `chat_id`, assistant `id`, model, messages, stream and optional `features`), and `/api/chat/completed` can signal completion/finalization. Updating a chat uses `POST /api/v1/chats/{id}` and history tree relationships. This richer flow likely provides the closest UI compatibility for externally generated messages, but is version-sensitive and must be exercised in the spike.

## Streaming / socket observations
- Open WebUI API documentation describes HTTP streaming for chat completions; OpenAI-compatible SSE uses incremental `data:` payloads and terminal `[DONE]` semantics, but event payloads and completion lifecycle can include Open WebUI-specific status/tool/source events.
- Conduit README documents its use of WebSocket-backed streaming, and its codebase should be inspected as an implementation reference; this does not establish the server's stable public websocket contract.
- No authoritative public stable WebSocket protocol contract was established in this research pass. Treat WebSocket/socket event formats as versioned internal protocol until repository/source inspection and live tests establish otherwise. Avoid building sync correctness around undocumented socket events; use them for timely updates with REST reconciliation as needed.

## Search and citations
Open WebUI's own web search is configured server-side. Search must be requested through Open WebUI, not through the direct provider or a client-side search implementation. Current backend-controlled flow references a `features.web_search` flag. The documented completion API can stream results, but exact source/citation fields, search status events, required server settings, and behavior on disabled search are not yet verified against a live version. Preserve unknown event metadata during research; normalize sources only after schema evidence.

## Version compatibility risks
- API route naming and request/response shapes are not a substitute for a compatibility matrix.
- `history.currentId` and legacy variants such as `current_id` have both appeared in docs/examples; confirm accepted spelling per version and isolate normalization in this crate.
- Chat update may merge partial history updates, but concurrent edits and deletion semantics need tests.
- External message injection may need both message arrays and the keyed history map, correct parent/child links, UUIDs, and lifecycle calls to render in the official frontend.
- Authentication may involve API keys, bearer tokens, cookies/SSO or proxy headers; do not assume a single auth path.
- Socket.IO/WebSocket events and reconnect behavior remain unverified.

## Typed-model policy
Create typed Rust representations only for observed and documented fields. Preserve unknown fields where safe for forward compatibility. Keep compatibility quirks here, not in app-core. Use fixture tests from sanitized captured traffic and test each supported server version. Never infer success from HTTP 2xx alone: read back chat and verify official UI behavior.

## Sources
- API endpoints: https://docs.openwebui.com/reference/api-endpoints
- Backend-controlled flow: https://docs.openwebui.com/reference/api-flow
- Import/export tree representation: https://docs.openwebui.com/features/chat-conversations/data-controls/import-export
- Conduit project (implementation reference): https://github.com/cogwheel0/conduit

## Remaining protocol research gate
Inspect current Open WebUI source/Conduit protocol code for socket lifecycle, API auth, exact search/citation events, version boundaries, and chat edits/deletes/folders/pins/tags. Validate through the mandatory live spike before deciding the canonical sync write strategy.
