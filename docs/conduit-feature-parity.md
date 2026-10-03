# Conduit feature parity (behavioral reference)

This is an evaluation matrix, not a promise to port Conduit. Flutter/Dart architecture is expressly not adopted. Source: https://github.com/cogwheel0/conduit (README and repository overview consulted 2026-10-03). Exact server/version feature support remains deployment-dependent.

| Feature | Relevance | Direct | Hybrid | Open WebUI | API/protocol | State | Intentional difference / edge cases | Tests |
|---|---|---|---|---|---|---|---|---|
| Native/local-first chat persistence | Critical | Yes | Yes | Local cache + server | SQLite + Open WebUI chat API | Planned | SQLite primary; remote unavailable must not block local chat | Not yet |
| Direct OpenAI-compatible inference | Critical | Yes | Normal route | Optional | OpenAI-compatible completions/SSE | Planned | Explicit capability negotiation; no provider-name conditionals | Not yet |
| Open WebUI chat access | Critical | N/A | Sync/capability | Yes | REST + possible socket events | Research | Protocol/version compatibility not assumed | Not yet |
| Streaming | Critical | Yes | Direct and capability routes | Yes | SSE; Open WebUI events to verify | Planned | Persist incrementally; cancellation and partial response handling | Not yet |
| Conversation trees/branching | Critical data property | Yes | Yes | Yes | Canonical model + history tree adapter | Designed, not implemented | Must retain parent/children and current branch; no lossy flattening | Not yet |
| Hybrid bidirectional sync | Defining product feature | N/A | Yes | Remote counterpart | Chat REST, durable queue, reconciliation | Blocked by Milestone 0 spike | No duplicate or lossy workaround absent approved decision | Not yet |
| Per-turn direct/Open WebUI routing | Defining | Direct | Yes | Open WebUI | App routing + completion API | Designed, not implemented | One capability turn must not permanently change route | Not yet |
| Web Search delegation | Initial capability only | No local implementation | Open WebUI on toggle | Server-owned | Open WebUI completion features/events | Research | Do not implement local web search; citations must be normalized | Not yet |
| Model discovery/selection | High | Provider model list | Provider + server | Open WebUI models | Provider-specific APIs | Planned | Capability/model availability varies | Not yet |
| Secure credentials | Critical | Secret Service | Both endpoints | Open WebUI auth | Linux Secret Service/D-Bus | Research | No plaintext fallback; no credentials in database/config | Not yet |
| Folders, pins, tags, rename/delete | Useful, scope per goal | Local | Bidirectional eventually | Server-side | Open WebUI chat metadata APIs | Unverified | Explicit conflict/deletion policy required | Not yet |
| Attachments/multimodal | Useful, later milestone | Provider dependent | Mixed | Server/provider dependent | Provider APIs + Open WebUI files | Later | Only expose capabilities supported by route | Not yet |
| Notes/channels/workspace/tools/Hermes agent | Not initial parity target | No | No | Open WebUI owns these; no dedicated UI initially | Open WebUI APIs | Out of initial scope | Do not copy Conduit's expanded feature surface or build local tool runtime | Not applicable |
| Local search / command palette / keyboard-first Qt UX | Relevant native UX | Yes | Yes | Yes | Local index/UI | Later UI work | Linux desktop-specific interaction | Not yet |

## Known reference edge cases
- Conduit is a fast-moving project and currently supports multiple backend modes and a broader scope than this product. Pin observations to upstream revision before detailed parity decisions.
- Conduit's README reports local-first persistence, secure platform credential storage, direct provider profiles, Open WebUI chat support, and WebSocket-backed streaming; this is behavioral evidence, not a guarantee of Open WebUI public protocol stability.
- Any proposed parity item must be evaluated for usefulness, complexity, native UX, maintenance cost, and whether Open WebUI itself can handle it.
