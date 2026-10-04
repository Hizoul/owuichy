# Conduit feature parity (behavioral reference)

This is an evaluation matrix, not a promise to port Conduit. Flutter/Dart architecture is expressly not adopted. Source: https://github.com/cogwheel0/conduit (README and repository overview consulted 2026-10-03). Exact server/version feature support remains deployment-dependent.

| Feature | Relevance | Direct | Hybrid | Open WebUI | API/protocol | State | Intentional difference / edge cases | Tests |
|---|---|---|---|---|---|---|---|---|
| Native/local-first chat persistence | Critical | Yes | Yes | Local cache + server | SQLite + Open WebUI chat API | M1 verified | SQLite primary; remote unavailable must not block local chat | Disk reopen, branch/upsert/list tests; QML smoke creates/loads chat |
| Direct OpenAI-compatible inference | Critical | Yes | Normal route | Optional | OpenAI-compatible completions/SSE | M1 verified | Explicit capability negotiation; no provider-name conditionals | Local mock API stream; M0 direct Ollama Cloud completion |
| Open WebUI chat access | Critical | N/A | Sync/capability | Yes | REST + possible socket events | REST spike verified | Protocol/version compatibility not assumed; sockets not yet verified | Live create/read/update/pull |
| Streaming | Critical | Yes | Direct and capability routes | Yes | SSE; Open WebUI events to verify | M1 direct route verified | Persist incrementally; cancellation and partial response handling remain later hardening | SSE chunk/done tests; single-message SQLite update; native QML smoke assistant response |
| Conversation trees/branching | Critical data property | Yes | Yes | Yes | Canonical model + history tree adapter | Spike verified | Must retain parent/children and current branch; no lossy flattening | Tree import/export tests; final local/remote consistency check |
| Hybrid bidirectional sync | Defining product feature | N/A | Yes | Remote counterpart | Chat REST, durable queue, reconciliation | M2 verified (2026-10-04) | No duplicate/flattening; new-copy recovery leaves old remote intact; server-side deletion ingestion remains future sync scope | Live import mappings + disposable upload exact readback; retry/conflict/race tests |
| Per-turn direct/Open WebUI routing | Defining | Direct | Yes | Open WebUI | App routing + completion API | Search spike verified; native M3 in progress | One capability turn must not permanently change route | Native route regression/live direct → search → direct pending |
| Web Search delegation | Initial capability only | No local implementation | Open WebUI on toggle | Server-owned | Open WebUI completion features/events | Spike verified; native UI M3 in progress | Do not implement local web search; citations must be normalized/rendered | Sanitized `search_web` output fixture exists; native streaming/sources pending |
| Model discovery/selection | High | Provider model list | Provider + server | Open WebUI models | Provider-specific APIs | M1 direct discovery verified | Capability/model availability varies | `/v1/models` mock; QML smoke discovers `smoke-model` |
| Provider configuration | Critical | Local profile | Local profile + sync target | Open WebUI profile | SQLite profile + credential reference | M1 verified | Profile config is separate from credential material | Profile reopen test; smoke profile persisted |
| Secure credentials | Critical | Secret Service | Both endpoints | Open WebUI auth | Linux Secret Service/D-Bus | M1 verified | No plaintext fallback; SQLite stores only `CredentialId` | Secret redaction test; live D-Bus store/read/delete |
| Folders, pins, tags, rename/delete | Useful, scope per goal | Local | Bidirectional eventually | Server-side | Open WebUI chat metadata APIs | Unverified | Explicit conflict/deletion policy required | Not yet |
| Attachments/multimodal | Useful, later milestone | Provider dependent | Mixed | Server/provider dependent | Provider APIs + Open WebUI files | Later | Only expose capabilities supported by route | Not yet |
| Notes/channels/workspace/tools/Hermes agent | Not initial parity target | No | No | Open WebUI owns these; no dedicated UI initially | Open WebUI APIs | Out of initial scope | Do not copy Conduit's expanded feature surface or build local tool runtime | Not applicable |
| Local search / command palette / keyboard-first Qt UX | Relevant native UX | Yes | Yes | Yes | Local index/UI | Later UI work | Linux desktop-specific interaction | Not yet |

## Known reference edge cases
- Conduit is a fast-moving project and currently supports multiple backend modes and a broader scope than this product. Pin observations to upstream revision before detailed parity decisions.
- Conduit's README reports local-first persistence, secure platform credential storage, direct provider profiles, Open WebUI chat support, and WebSocket-backed streaming; this is behavioral evidence, not a guarantee of Open WebUI public protocol stability.
- Any proposed parity item must be evaluated for usefulness, complexity, native UX, maintenance cost, and whether Open WebUI itself can handle it.
