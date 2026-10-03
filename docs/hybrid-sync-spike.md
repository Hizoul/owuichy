# Critical hybrid synchronization spike

**Milestone 0 status: BLOCKED — not executed live.** Local discovery found a likely Open WebUI instance at `http://127.0.0.1:34807` (`/api/config` returned HTTP 401), but no authentication was available; no local provider endpoint was found at the usual Ollama port, and no direct-provider credentials/config were supplied. The official frontend could not be opened through the available browser/desktop tools. Do not claim protocol success based on documentation or a simulated fixture. Do not use personal/production data; this spike should use a disposable test account and non-sensitive prompts.

## Required flow and current evidence

| Step | Acceptance criterion | Evidence/status |
|---:|---|---|
| 1 | Connect directly to an OpenAI-compatible provider | Not run: provider endpoint/credentials unavailable |
| 2 | Generate conversation without Open WebUI participating | Not run |
| 3 | Persist that conversation into Open WebUI | Not run |
| 4 | Open official Open WebUI frontend | Not run: local service identified, but auth/browser access unavailable |
| 5 | Verify conversation appears correctly | Not run |
| 6 | Continue conversation from Open WebUI | Not run |
| 7 | Synchronize those changes back into prototype | Not run |
| 8 | Continue conversation directly against provider | Not run |
| 9 | Synchronize it back into Open WebUI again | Not run |
| 10 | Submit native prototype turn via Open WebUI with Web Search enabled | Not run; exact server configuration unknown |
| 11 | Receive response and sources/citations | Not run |
| 12 | Normalize into local canonical conversation representation | Not run |
| 13 | Send next ordinary turn directly to provider | Not run |
| 14 | Verify mixed-route conversation in both clients | Not run |

## Research-derived hypotheses (not spike results)
- Open WebUI documents persistent chat endpoints and a backend-controlled generation flow. Its import/export representation is tree-shaped (`parentId`, `childrenIds`, `history.currentId`).
- The Open WebUI chat completion surface has server-side capability behavior and a web-search feature option in current flow documentation; source/citation event schema and exact current-version behavior remain unverified.
- Import is not an acceptable synchronization workaround: it assigns new IDs and repeated imports create duplicates. No duplicate conversations or flattening is an approved workaround.
- The integration likely requires both canonical chat tree updates and completion lifecycle actions; REST read-back and official UI inspection must verify writes.

## Execution record template
Complete on a disposable instance and record versions/commit refs and sanitized request/response evidence without secrets:
- Open WebUI version / deployment config:
- Provider name/protocol/model and endpoint type (redact URL secrets):
- Client/prototype revision:
- Authentication method (type only):
- Steps 1–9 observations and chat/message ID mapping:
- Search enabled mechanism, emitted status/source/citation event samples:
- Steps 10–14 observations:
- Tree consistency/official UI check:
- Failure modes, unsupported behavior, retries/reconnect:
- Go/no-go and required architecture decisions:

## Stop condition
This spike remains a prerequisite to full synchronization implementation. If supported Open WebUI behavior blocks the exact flow, document the constraint and present a scoped architecture decision before changing the goal. Continue only with work that does not presume a failed protocol path; ask for access when required.

## References
- https://docs.openwebui.com/reference/api-flow
- https://docs.openwebui.com/reference/api-endpoints
- https://docs.openwebui.com/features/chat-conversations/data-controls/import-export
