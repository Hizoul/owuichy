# Open WebUI protocol research notes

**Status:** Milestones 0–4 paths were live-tested against Open WebUI `0.11.4` on 2026-10-04. These observations are deployment-specific, not a cross-version compatibility promise. Sources include Open WebUI's [server-side tool-calling flow](https://docs.openwebui.com/reference/server-side-tool-calling/).

## Milestone 1 boundary
The direct-only native app uses the separate OpenAI-compatible provider crate and does not require or call Open WebUI. No Open WebUI protocol behavior changed in Milestone 1. After the final mixed-route writes, the user refreshed the same official chat and confirmed the latest direct reply rendered; source-card appearance was not separately reported.

## Milestone 2 implementation status
`crates/openwebui-protocol` has a typed REST client for password sign-in, API-key bearer auth, capability discovery, chat retrieval, chat creation, chat updates, and disposable-chat deletion. Requests have a bounded timeout. `app-core` stores instance metadata and a credential reference in SQLite while keeping secret material in Secret Service. The importer reconstructs the full message tree, active tip, per-instance message mappings, Unix-second timestamps, and safe wire extensions; reimports reuse mapped local UUIDs and reject disappeared remote messages rather than deleting local data. Local upload creates or updates the mapped chat, performs GET readback, reconciles returned message IDs, and only then persists the verified imported state. These import/upload/readback paths were exercised against the configured live instance on 2026-10-04 as well as mock-server and Secret-Service tests.

The production adapter exports the canonical conversation tree as Open WebUI `chat.history`, derives `childrenIds` from canonical parent links, preserves the selected active tip, and translates local message IDs through a supplied local-to-remote map. Import validates parent IDs and graph acyclicity, requires the current message to be a leaf, and rejects missing mapped messages rather than silently deleting local state. Open WebUI import/export documents message `timestamp` in Unix seconds, so the adapter converts canonical millisecond timestamps accordingly. It preserves the observed `sources` and `output` fields for citations/search reconciliation while discarding unrelated unknown fields. Completed `search_web` output and `sources[]` are normalized into canonical `Source` blocks. A `Reasoning` block currently returns an explicit unsupported-content error. The crate owns the Search request, task-ack/chat-poll stream, SSE fallback, and completion response parser; direct OpenAI-compatible SSE decoding remains in `provider-openai`.

## Live instance observation (2026-10-03)

Authenticated access to `https://chat.mmb2.click` succeeded. The instance reported WebSocket support, and the test account exposed `nemotron-3-nano:30b`. Direct Ollama Cloud inference used `https://ollama.com/v1` with `nemotron-3-nano:30b-cloud`. The prototype created, read, updated, and re-read one remote chat through `/api/v1/chats/new` and `/api/v1/chats/{id}`; direct assistant content matched on readback. The user confirmed the same chat was visible in the official UI and continued it there with `new msg`; a later API pull synchronized that user turn into local SQLite. The final mixed-route remote/local tree was verified through authenticated API and SQLite. After the final writes, the user refreshed the same official chat and confirmed the latest direct `7 + 8` reply was visible; source-card appearance was not separately reported.


## Distinct interfaces

### Chat completion
Current endpoint documentation describes `POST /api/chat/completions`, an OpenAI-compatible chat completion surface for Open WebUI-managed models, with streaming and server-side tool support. It is distinct from direct provider `/v1/chat/completions`. It can process capabilities and Open WebUI-specific request fields; do not treat it as a plain proxy. The documented web API surfaced `features.web_search` in backend-controlled flow material, but the search request/options and citations must be confirmed with the actual target version.

### Persistent chat state
Open WebUI documents `POST /api/v1/chats/new`, `GET /api/v1/chats`, `GET /api/v1/chats/{id}`, and `POST /api/v1/chats/{id}` patterns in its backend-controlled flow. Authenticated API operations require supported credentials (commonly bearer API key/token). Creating/updating persistent UI-visible conversations is separate from merely receiving a completion.

The official import/export schema represents a conversation with `chat.history.currentId` and `chat.history.messages` indexed by message ID. Messages carry `id`, `parentId`, `childrenIds`, role, content, timestamp, optional model and completion metadata. This is a tree; `currentId` selects the active branch tip. Top-level `chat.messages` may serve compatibility roles; the protocol adapter currently treats `history.messages` and parent links as authoritative after validation. Repeated production imports reuse instance-scoped local mappings; the separate UI import/export workflow is not used as a sync API.

### Backend-controlled generation lifecycle
The verified Search request is `POST /api/chat/completions` with `model`, active-branch `messages`, `stream:true`, `chat_id`, assistant `id`, `session_id`, `user_message` (the synced, mapped user node), and `features: {"web_search":true}`. Before POST, the native app uploads and reads back the updated tree with the mapped assistant placeholder as `history.currentId`, including `done:false`, `model`, `modelName`, and `modelIdx`. Open WebUI 0.11.4 returns `{"status":true,"task_ids":[...],"chat_id":"..."}` instead of SSE for this task-enabled flow. The adapter polls `GET /api/tasks/chat/{chat_id}` and `GET /api/v1/chats/{id}`; growing chat-record content becomes incremental deltas, and a non-prefix server revision becomes a replacement delta. When tasks finish, a final GET imports content, `output`, and sources back into the same local assistant ID. The live disposable test received multiple deltas and structured sources. SSE remains supported as a fallback for deployments returning an event stream.

## Streaming / socket observations
- Task-enabled Web Search is incrementally observed through REST polling; the protocol does not require an undocumented Socket.IO event contract for correctness.
- Other Open WebUI API deployments may return OpenAI-compatible SSE with incremental `data:` payloads and `[DONE]`; the adapter retains an SSE parser path.
- Conduit README documents its use of WebSocket-backed streaming, and its codebase should be inspected as an implementation reference; this does not establish the server's stable public websocket contract.
- The native app does not use WebSocket/socket events for Search or sync. This avoids binding M3 correctness to versioned internal events; task/chat REST polling is the tested path.

## Search and citations
Open WebUI's own web search is configured server-side. Search was requested through Open WebUI, not through the direct provider or a client-side search implementation. The live request used `features.web_search=true`; the stored assistant message's `output` contained a completed `function_call` named `search_web` and a `function_call_output` with the same `call_id`. In this deployment, the function output had a text block containing a JSON array of `{title, link, snippet}` results, while the separate assistant `sources` field was empty. The production importer correlates the call/output IDs, parses only completed function results (never model prose), and normalizes them to canonical sources. Sanitized tests cover both direct `sources[]` values and `output` function-call records; a live M3 request retained its structured sources after readback. Keep this parsing version-scoped and add fixtures for other supported versions before widening compatibility.

## Version compatibility risks
- Open WebUI 0.11.4 does not expose `features.web_search` in `/api/config` on the tested instance. When absent, discovery reads the authenticated user's `permissions.features.web_search` from `/api/v1/auths/`; if this optional endpoint is unavailable, Web Search remains unknown without blocking model discovery. The test user's API key has this permission; a live Search plus ordinary follow-up completed without changing group/admin settings. Permission alone does not establish whether another deployment has a working search provider.
- Omitting `user_message` from a completion request produced a remote assistant with `parentId:null` despite an uploaded linked placeholder. Both UIs then showed only the active root answer, although older messages remained in the history map. A disposable live test now asserts the active tip and both parent links locally and remotely after Search and ordinary turns; the user subsequently reported verifying the updated native flow. Previously broken histories were not rewritten.
- API route naming and request/response shapes are not a substitute for a compatibility matrix.
- `history.currentId` and legacy variants such as `current_id` have both appeared in docs/examples; confirm accepted spelling per version and isolate normalization in this crate.
- Chat update may merge partial history updates, but concurrent edits and deletion semantics need tests.
- The documented `POST /api/v1/chats/{id}` update flow describes merging chat data; no documented ETag/`If-Match` or other conditional-write mechanism was established in this review. App-core therefore refuses all writes to an existing mapped chat and records a Conflict until a concurrency-safe contract is verified. A preflight GET alone would leave a race window. This blocks existing-chat sync and Open WebUI inference turns, since completion setup also needs to update the mapped chat with a placeholder; only initial remote chat creation remains available. No live write was attempted for this change.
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

## M2 live REST verification (2026-10-04)
The ignored integration test `crates/app-core/tests/openwebui_live_sync.rs` was run against the configured instance using credentials supplied through the process environment (values were not logged). With `OWUI_LIVE_IMPORT_CHAT_ID` set to the existing target chat, it imported the chat read-only, asserted a non-empty message tree plus instance-scoped conversation/message mappings, then created a disposable local conversation through app-core's real auth/capability/queue path. The test verified Completed state and exact GET readback of remote chat ID, title, active tip and message IDs, then sent DELETE for only that new probe. The post-delete GET returned 401/404; 401 can also mean authentication/authorization failure, so the test records the DELETE as accepted but does not treat that status alone as conclusive proof of absence. The existing target chat was not modified.

## M3 live verification (2026-10-04)
The ignored `openwebui_live_sync` integration test ran with the configured account and a disposable chat. It selected the verified `nemotron-3-nano:30b` model, uploaded/read back the mapped assistant placeholder, observed multiple incremental Search updates, imported at least one normalized source, and attempted DELETE only on that probe. The post-delete GET returned 401/404; DELETE was accepted, but that status alone is ambiguous, so absence is not claimed as independently confirmed. The existing target chat was imported read-only and not modified.

## M4 ordinary Open WebUI inference
The same live test continued on the same disposable chat with a second ordinary turn. The native/core path selected the Open WebUI model, updated/read back the mapped assistant placeholder, sent the common streaming request with `features.web_search=false`, consumed the response, and imported it into the same canonical conversation. Mock assertions verify the false feature flag; Direct provider selection remains independent.

## M5 text attachments
The native picker stages UTF-8 text files only (`.txt`, `.md`, `.markdown`, `.csv`, `.json`, `.yaml`, `.yml`, `.toml`) with a 512 KiB per-file and 1 MiB per-message cap. A `TextAttachment` content block stores the filename, media type, and text in the local conversation. Direct OpenAI-compatible prompts and Open WebUI chat content serialize the block as `[Attachment: filename]\ncontents`; this is text inclusion, not a server-side file upload. When reimporting a locally mapped user message, the adapter removes the exact marker suffix and preserves the existing structured attachment block to avoid duplicating its contents. Arbitrary remote marker text is not interpreted as a local attachment. Images, binary attachments, Open WebUI file IDs, and upload endpoints remain unsupported.

## M5 chat-scoped task cancellation
The Open WebUI `v0.11.4` source defines `POST /api/tasks/chat/{chat_id:path}/stop` with `get_verified_user` and an explicit saved-chat/session ownership check, then awaits `stop_item_tasks`. The corresponding `GET /api/tasks/chat/{chat_id:path}` is used to verify that the chat's task list is empty. The client MUST NOT call global `GET /api/tasks` or `POST /api/tasks/stop/{task_id}`; those endpoints are admin-only and operate on a global task namespace. `app-core` additionally requires the conversation to be Synced to the selected instance and to have a remote chat mapping before stopping. A mock authenticated REST test verifies the route and task-list readback; the live M5 disposable-chat test stopped its own long Search task and confirmed an empty task list before cleanup.

## M6 conversation rename live verification
The live ignored `openwebui_live_sync` test created a disposable conversation through the production app-core sync queue, renamed it locally, processed the queued upsert, and fetched the exact same remote chat through the authenticated REST client. It asserted queue state `Completed`, the local title, and `chat.title` all matched `Live rename acceptance probe`. The test was run with `OWUI_HOST` as the base URL and credentials loaded from `.env` without printing their values; cleanup targets only the disposable chat.

## Remaining protocol work
Milestones 0–5 are verified, including bounded text attachments and chat-scoped task cancellation. Open WebUI file uploads, image payloads, and versioned socket/file compatibility require protocol research before implementation. Auth/version compatibility and chat edits/deletes/folders/pins remain version-sensitive; REST readback remains the sync correctness mechanism.
