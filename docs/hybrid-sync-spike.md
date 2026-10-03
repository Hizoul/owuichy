# Critical hybrid synchronization spike

**Milestone 0 status: VERIFIED COMPLETE (2026-10-03).** The mandatory flow was exercised against Open WebUI `0.11.4` and Ollama Cloud using `nemotron-3-nano:30b` (direct tag `nemotron-3-nano:30b-cloud`). The final remote state was checked through authenticated REST and local SQLite. After the final mixed-route writes, the user refreshed the same official chat and confirmed the latest direct answer was visible. The source-card appearance was not separately called out in the user's confirmation.

## Required flow and evidence

| Step | Acceptance criterion | Evidence/status |
|---:|---|---|
| 1 | Connect directly to an OpenAI-compatible provider | Direct Ollama Cloud `/v1/chat/completions` completed HTTP 200 using `nemotron-3-nano:30b-cloud`. |
| 2 | Generate a conversation without Open WebUI participating | Rust probe generated the initial answer directly and persisted the canonical conversation in SQLite. |
| 3 | Persist that conversation into Open WebUI | `POST /api/v1/chats/new`, followed by `GET /api/v1/chats/{id}`; readback assistant content matched local content. |
| 4 | Open the official Open WebUI frontend | User opened the exact chat in the official UI. |
| 5 | Verify the conversation appears correctly | User confirmed the intended conversation was visible. The target chat ID remained the same throughout the remainder of the probe. |
| 6 | Continue the conversation from Open WebUI | User typed `new msg` in the UI; the official chat showed an assistant response. |
| 7 | Synchronize those changes back into the prototype | Authenticated `GET /api/v1/chats/{id}` imported the remote tree into local SQLite; exact user text was present and the conversation had 4 messages at that stage. |
| 8 | Continue directly against the provider | A later Rust direct turn used the direct Ollama Cloud endpoint and the existing local active branch. |
| 9 | Synchronize it back into Open WebUI again | `POST /api/v1/chats/{id}` returned HTTP 200; immediate GET readback matched the direct assistant response. |
| 10 | Submit a native-prototype turn through Open WebUI with Web Search enabled | Authenticated `POST /api/chat/completions` used `stream=true`, `chat_id`, assistant `id`, `session_id`, and `features.web_search=true`; server returned HTTP 200 and persisted a `search_web` function call. |
| 11 | Receive response and sources/citations | The persisted assistant message contained completed `function_call` / `function_call_output` records. Each search result was JSON in a text block with `title`, `link`, and `snippet`; the separate `sources` array was empty. Two live search turns each yielded 5 results. |
| 12 | Normalize into local conversation representation | The adapter correlated `search_web` call IDs with function outputs, parsed the JSON result list into typed `Source` records, and persisted them in SQLite. Tests cover the captured response shape and source persistence. |
| 13 | Send the next ordinary turn directly to the provider | After the last search turn, the next ordinary prompt used direct Ollama Cloud (`nemotron-3-nano:30b-cloud`), not Open WebUI inference. |
| 14 | Verify the mixed-route conversation remains valid in both clients | Final authenticated GET and local SQLite each contained 14 messages and 10 structured sources across 2 search answers, with 0 broken parent/child links. After those writes, the user refreshed the same official chat and confirmed the latest direct `7 + 8` answer rendered. They did not separately report the search source-card appearance. |

## Verified protocol observations

- Authenticated chat read/update endpoints worked for the test account. Conversation and per-message mappings kept local IDs independent from remote IDs.
- The server-side Web Search request used the supported backend completion flow. A chat placeholder was stored first; the completion request carried `chat_id`, assistant `id`, `session_id`, and the explicit `features.web_search` flag.
- In this deployment, search sources were not in `message.sources`. They were embedded in `message.output` as a `function_call` named `search_web` and a `function_call_output` sharing its `call_id`. The output contained one or more text blocks whose text parsed as a JSON array of `{title, link, snippet}` records. Do not infer sources from the model's prose or inline URLs.
- The prototype uses the returned source list as typed local `Source` values and re-exports them in the message `sources` field. The final API pull confirmed those 10 sources survived direct-turn synchronization.
- Source and tree formats remain version-sensitive; the verified behavior applies to Open WebUI `0.11.4` and must be isolated behind the protocol adapter.

## Reproduction

From the repository root, with the local ignored `.env` containing the approved test credentials and `OLLAMA_API_KEY`:

```sh
cargo fmt --manifest-path spike/Cargo.toml -- --check
cargo test --manifest-path spike/Cargo.toml
cargo clippy --manifest-path spike/Cargo.toml --all-targets -- -D warnings
cargo run --manifest-path spike/Cargo.toml -- pull ea07dbdf-c26a-41f3-8cf6-d9e32d66217e
```

The spike also supports `direct <remote-chat-id> <prompt>` and `search <remote-chat-id> <prompt>`. It uses `/tmp/hybrid-spike.sqlite3` by default; set `HYBRID_SPIKE_DB` to choose another local test database. No credentials are printed or committed.

## Go/no-go and remaining scope

**Go for Milestone 2.** The protocol/data gate passed, and the user refreshed the same official chat after final mixed-route writes and confirmed the latest direct answer rendered. The final tree/source counts and relationships were verified by API/SQLite. The UI source-card appearance was not separately reported, so Milestone 3 should continue to test citation rendering explicitly. Production sync still needs durable retries, conflict handling, and bidirectional metadata semantics.

## References
- https://docs.openwebui.com/reference/api-flow
- https://docs.openwebui.com/reference/api-endpoints
- https://docs.openwebui.com/features/chat-conversations/data-controls/import-export
