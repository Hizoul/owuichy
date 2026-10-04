# Conduit feature parity (behavioral reference)

This is an evaluation matrix, not a promise to port Conduit. Flutter/Dart architecture is expressly not adopted. Source: https://github.com/cogwheel0/conduit (README and repository overview consulted 2026-10-03). Exact server/version feature support remains deployment-dependent.

| Feature | Relevance | Direct | Hybrid | Open WebUI | API/protocol | State | Intentional difference / edge cases | Tests |
|---|---|---|---|---|---|---|---|---|
| Native/local-first chat persistence | Critical | Yes | Yes | Local cache + server | SQLite + Open WebUI chat API | M1 verified | SQLite primary; remote unavailable must not block local chat | Disk reopen, branch/upsert/list tests; QML smoke creates/loads chat |
| Direct OpenAI-compatible inference | Critical | Yes | Normal route | Optional | OpenAI-compatible completions/SSE | M1 verified | Explicit capability negotiation; no provider-name conditionals | Local mock API stream; M0 direct Ollama Cloud completion |
| Open WebUI chat access | Critical | N/A | Sync/capability | Yes | REST + possible socket events | REST spike verified | Protocol/version compatibility not assumed; sockets not yet verified | Live create/read/update/pull |
| Streaming | Critical | Yes | Direct and capability routes | Yes | Provider SSE; Open WebUI SSE fallback or task-ack/chat REST polling | M3 Search stream verified (2026-10-04) | Search updates are incremental; cancellation and partial-response recovery remain M5 hardening | SSE/task tests; live multi-delta Search; native QML smoke direct response |
| Conversation trees/branching | Critical data property | Yes | Yes | Yes | Canonical model + history tree adapter | Spike verified | Must retain parent/children and current branch; no lossy flattening | Tree import/export tests; final local/remote consistency check |
| Hybrid bidirectional sync | Defining product feature | N/A | Yes | Remote counterpart | Chat REST, durable queue, reconciliation | M2 verified (2026-10-04) | No duplicate/flattening; new-copy recovery leaves old remote intact; server-side deletion ingestion remains future sync scope | Live import mappings + disposable upload exact readback; retry/conflict/race tests |
| Per-turn direct/Open WebUI routing | Defining | Direct | Yes | Open WebUI | App routing + completion API | Hybrid Search M3 verified; full Open WebUI mode M4 in progress | One Search turn does not permanently change route; ordinary sends remain direct | QML one-shot reset; direct smoke; live Search task stream |
| Web Search delegation | Initial capability only | No local implementation | Open WebUI on toggle | Server-owned | `features.web_search`, task ACK, task/chat REST polling (SSE fallback) | M3 verified (2026-10-04) | Do not implement local web search; local source blocks preserve remote citations | Completed-output fixtures; live multi-delta answer/source readback |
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
