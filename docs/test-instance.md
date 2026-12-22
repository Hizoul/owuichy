# Managed Open WebUI test instance

Integration tests need a real Open WebUI server without inference cost or
credentials. `scripts/owui-test-instance.sh` starts a disposable Podman pod with
two containers:

- **Open WebUI**, pinned to `0.14.3`
  (`ghcr.io/open-webui/open-webui@sha256:49abb55aed2a250949a39c37078a997b8ab3df6a4dee1affc3e52f706349d076`,
  the multi-arch index digest; linux/amd64 resolves to
  `sha256:ae2ef439620b3f3b1feeddcbf2ef153710788b7a0092b97095358518bff0851f`),
  with a fresh data volume.
- **A scripted OpenAI-compatible provider**
  (`scripts/test-openai-provider.py`, running on
  `docker.io/library/python:3.12-slim@sha256:4a68d3169325c47e1bafbb86425220f03fbdff6f079a419e8d39407183288217`).

Both share one pod network namespace, so Open WebUI reaches the provider at
`http://127.0.0.1:9000/v1` exactly as if it were a local OpenAI-compatible
server. The provider publishes a second host port for test control and request
inspection. Nothing leaves the machine after the two images are pulled.

The harness runs where the Podman socket lives (a normal host or the agent
sandbox), **not** inside `ci/Containerfile`'s build container, which has no
Podman socket.

## Commands

```sh
# Start, bootstrap a synthetic admin + API key, write .owui-test/env.sh.
scripts/owui-test-instance.sh start

# Run the smoke checks against the running instance.
scripts/owui-test-instance.sh smoke

# Full clean-state cycle: start -> smoke -> stop -> assert nothing is left.
scripts/owui-test-instance.sh start --smoke

scripts/owui-test-instance.sh status      # pod/volume state
scripts/owui-test-instance.sh env         # path of the env file
scripts/owui-test-instance.sh stop        # remove only this harness's pod/volume
scripts/owui-test-instance.sh restart
```

`start` is idempotent while the recorded instance is alive. `stop` removes only
the pod and volume named in `.owui-test/instance`; it never touches other
containers. The env file and instance marker are deleted by `stop`.

Requirements on the harness machine: `podman`, `curl`, `python3`. The first
`start` pulls both images (network required once).

## Env file (`.owui-test/env.sh`)

Source it (`set -a; . .owui-test/env.sh; set +a`). The file is mode 0600 and
contains only synthetic test credentials.

| Field | Meaning |
| --- | --- |
| `OWUI_TEST_INSTANCE` | 8-hex instance id used in pod/volume names |
| `OWUI_TEST_POD`, `OWUI_TEST_VOLUME` | resources owned by this instance |
| `OWUI_TEST_STATE_DIR` | where the env file and provider log live |
| `OWUI_TEST_IMAGE`, `OWUI_TEST_VERSION` | pinned Open WebUI image and version |
| `OWUI_TEST_URL` | base URL reachable from the machine that ran `start` |
| `OWUI_TEST_CONTAINER_URL` | same instance as `http://host.containers.internal:<port>`, for tests inside the CI container |
| `OWUI_TEST_PROVIDER_URL` | scripted provider base URL (control + `/v1`) |
| `OWUI_TEST_PROVIDER_LOG` | host copy of the provider JSONL request log |
| `OWUI_TEST_EMAIL`, `OWUI_TEST_PASSWORD` | synthetic admin account |
| `OWUI_TEST_API_KEY` | synthetic Open WebUI API key (`Authorization: Bearer ...`) |
| `OWUI_TEST_MODEL_PLAIN` / `_SLOW` / `_DROP` / `_ASK_USER` / `_ERROR` | workspace model ids (`test/<scenario>`) |
| `OWUI_TEST_SCENARIO_MODELS` | all workspace models created during bootstrap |

The workspace models are created through `POST /api/v1/models/create` with
`meta.builtinTools.user_input=true` and `meta.capabilities.builtin_tools=true`
so the built-in `ask_user` tool is offered deterministically. Each one is based
on the matching provider model (`scenario/plain`, ...), so the provider still
selects the scenario from the base model id.

Ports are random free high ports, published on `OWUI_TEST_BIND_ADDRESS`
(default `0.0.0.0`). Publishing on the podman bridge is required for
`host.containers.internal` to work from other containers; set
`OWUI_TEST_BIND_ADDRESS=127.0.0.1` only if everything runs on the host itself.
`OWUI_TEST_HOST` forces a specific host name when the harness resolves the base
URL.

Open WebUI runs with `ENABLE_OPENAI_API=true`, `ENABLE_OLLAMA_API=false`,
`OPENAI_API_BASE_URL=http://127.0.0.1:9000/v1`, a fixed synthetic
`WEBUI_SECRET_KEY`, `ENABLE_API_KEYS=true` (the 0.14 default is `false`),
`ENABLE_VERSION_UPDATE_CHECK=false`, `ANONYMIZED_TELEMETRY=false`,
`DO_NOT_TRACK=true`, `OFFLINE_MODE=true` and the OpenAI embedding engine pointed
at the scripted provider, so no model or telemetry download is attempted. Its
data lives in a named volume created and removed by the harness.

## Scenarios

Selected from the request's `model` field. Any id ending in a scenario name
(`scenario/<name>` or `test/<name>`) selects it; anything else (title/tag
generation, probes, `owui-test-default`) is answered with plain text so
auxiliary Open WebUI requests cannot break a test.

| Scenario | Behaviour |
| --- | --- |
| `scenario/plain` | plain text reply, word-sized SSE deltas; non-stream JSON as well |
| `scenario/slow-stream` | configurable delay before the first token, then slow deltas (`slow_first_token_delay_s`, `slow_chunk_delay_s`) |
| `scenario/drop` | sends a few deltas, then truncates the chunked HTTP body mid-SSE (`curl` exit 18) |
| `scenario/ask-user` | emits an OpenAI `tool_calls` delta invoking `ask_user` with valid 0.14 arguments; **fails loudly (HTTP 500)** when the request's `tools` does not contain `ask_user` |
| `scenario/error` | HTTP error (`error_status`, default 500) with an OpenAI-shaped error body |

The `ask_user` arguments match Open WebUI 0.14's schema:
`{"questions":[{"id","header","question","options":[{"label","description"}],"allow_other"}], "allow_other":true, "timeout_ms":120000}`,
1–3 questions with 2–3 options each. If the conversation already contains a
`tool` result, the provider answers with plain text instead of asking again.

### Control endpoints (scripted provider)

| Endpoint | Purpose |
| --- | --- |
| `GET /health` | liveness |
| `GET /v1/models` | OpenAI model list, one id per scenario |
| `GET /__control/requests[?since=N]` | logged requests (`method`, `path`, headers with `Authorization` redacted, JSON body, resolved `scenario`) |
| `POST /__control/reset` | clear the in-memory log and truncate the JSONL file |
| `GET/POST /__control/config` | read/merge timing, text, drop point, error status, ask-user question count |
| `POST /__control/scenario` | map a model id to a scenario, or change the default |

Example: assert that Open WebUI offered the builtin tool:

```sh
. .owui-test/env.sh
curl -s "$OWUI_TEST_PROVIDER_URL/__control/reset" >/dev/null
curl -s -X POST "$OWUI_TEST_URL/api/chat/completions" \
  -H "Authorization: Bearer $OWUI_TEST_API_KEY" -H 'Content-Type: application/json' \
  -d '{"model":"test/ask-user","messages":[{"role":"user","content":"ask"}],"stream":true,"session_id":"probe"}'
curl -s "$OWUI_TEST_PROVIDER_URL/__control/requests" |
  python3 -c 'import json,sys; print([t["function"]["name"] for e in json.load(sys.stdin)["requests"] for t in (e["body"] or {}).get("tools", []) if "function" in t])'
```

## Running tests inside the CI container

Tests that run in `ci/Containerfile`'s image reach the instance through
`host.containers.internal`:

```sh
OWUI_CONTAINER_URL="$(bash -c '. .owui-test/env.sh; echo "$OWUI_TEST_CONTAINER_URL"')"

podman run --rm \
  --env-file .owui-test/env.sh \
  --env OWUI_TEST_URL="$OWUI_CONTAINER_URL" \
  --env OWUI_LIVE_TESTS=1 \
  localhost/owuichy-ci \
  dbus-run-session -- bash -lc 'cargo test -p openwebui-protocol -- --ignored'
```

`OWUI_LIVE_TESTS=1` gates the opt-in live tests; without it they stay ignored.

## Scenario tests (regression coverage against the running instance)

`crates/openwebui-protocol/tests/owui_test_instance.rs` drives the production
client against the running instance on an existing (multi-turn) chat:

| Test | Scenario |
| --- | --- |
| `slow_stream_on_an_old_chat_persists_the_whole_reply` | `scenario/slow-stream` on a two-turn chat; asserts every delta arrives and the streamed text equals the persisted reply (`done:true`) |
| `ask_user_pause_is_visible_in_the_chat_record_and_runs` | `scenario/ask-user`; asserts the client reports `AwaitingUserInput { tool: "ask_user" }`, the run listing stays empty and the stored assistant keeps the pending `function_call` |
| `rest_chat_update_cannot_answer_a_paused_question` | documents that a non-browser client cannot answer: the chat update accepts the write but drops the assistant `output` change |

Run them the same way as the other live tests:

```sh
podman run --rm \
  --env-file .owui-test/env.sh \
  --env OWUI_LIVE_TESTS=1 \
  -v "$PWD":/workspace -v /dev/null:/workspace/.cargo/config.toml:ro \
  -w /workspace localhost/owuichy-ci \
  cargo test -p owuichy-openwebui-protocol --test owui_test_instance -- --ignored
```

(`/dev/null` over `.cargo/config.toml` neutralizes the host's clang/mold linker
configuration; the image builds with the default toolchain.) The tests configure
the scripted provider through `/__control/config`, so they need
`OWUI_TEST_PROVIDER_URL` from the env file.

Pre-fix behaviour of the same wire shapes, recorded by running the two protocol
scenarios against the tree before the fix:

```
pre-fix ask_user outcome: Open WebUI completion response did not contain assistant content
pre-fix slow-stream content after the stream ended: "Scripted test "
```

i.e. the paused turn was reported as a local end of the stream (rendered as
"response ended locally … the remote task may still be running") and a still
writing turn was cut off after its first chunk. Both are now covered by
`crates/openwebui-protocol/tests/completion_pause.rs`, which fails on the
pre-fix code and passes after it.

## Open WebUI 0.14.3 behaviour observed with this harness

Recorded on 2026-12-22 against the pinned image (single uvicorn worker, no
Redis, so runs are tracked in-process):

- A plain `POST /api/chat/completions` without `chat_id` streams the provider's
  SSE back to the client unchanged.
- With `chat_id` + assistant `id` + `session_id`, the server answers
  `{"status":true,"chat_id":...,"run_ids":[...]}` and completes the stored chat
  asynchronously; the assistant message ends with `done:true` and structured
  `output` items.
- The provider receives 27 builtin tools, including `ask_user`, whenever
  `session_id` is present (builtin tools default on; `function_calling` defaults
  to `native`). Without `session_id` the builtin tools are not offered.
- `scenario/ask-user` pauses the run as expected: the stored assistant message
  stays `done:false` with `output[0] = {type:"function_call", name:"ask_user",
  status:"pending", tool_id:"builtin:ask_user"}`, and
  `GET /api/v1/chats/{id}/runs` returns `{"run_ids":[]}` while waiting for the
  browser answer.
- `GET /api/v1/chats` needs the trailing slash (`/api/v1/chats/`); the bare path
  returns the web app HTML.

## Guarantees and limits

- No inference cost: every reply is generated by the scripted provider.
- No production credentials: `.env`, `chat.mmb2.click` and host keyrings are
  never read or copied; the admin account and API key are synthetic and live in
  the disposable volume.
- The provider log redacts `Authorization`, `Cookie`, `x-api-key` and similar
  headers; only their presence is kept.
- The instance is single-process and in-memory for run tracking; do not scale
  Open WebUI workers for these tests.
- WebSocket/socket.io support is left at the image default so transport bugs
  still surface.
- `stop` (and the `start` failure trap) removes only the pod and volume recorded
  in `.owui-test/instance`.
