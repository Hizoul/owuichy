#!/usr/bin/env python3
"""Scripted OpenAI-compatible provider for deterministic Open WebUI integration tests.

No third-party dependencies and no model inference: every response is generated
from a scenario name taken from the request's ``model`` field.

Scenarios
---------
``scenario/plain``        plain text, streamed in small deltas (non-stream JSON too)
``scenario/slow-stream``  delay before the first token, then slow deltas
``scenario/drop``         start an SSE stream and abort the HTTP body mid-response
``scenario/ask-user``     emit an OpenAI ``tool_calls`` delta invoking Open WebUI's
                          built-in ``ask_user`` tool (fails loudly when Open WebUI
                          did not offer the tool)
``scenario/error``        respond with a configurable HTTP error status

Any other model id (Open WebUI title/tag generation, embeddings, probes) is
answered with plain text so auxiliary requests cannot break a test.

Control surface (JSON)
----------------------
``GET  /health``                  liveness
``GET  /v1/models``               OpenAI model list (one entry per scenario)
``POST /v1/chat/completions``     chat completions, streaming and non-streaming
``POST /v1/completions``          legacy text completions (Open WebUI tasks)
``POST /v1/embeddings``           deterministic embeddings (RAG without a model)
``GET  /__control/requests``      logged requests, optionally ``?since=<n>``
``POST /__control/reset``         drop the request log and restore default config
``GET  /__control/config``        current configuration
``POST /__control/config``        merge configuration (delays, drop point, text, ...)
``POST /__control/scenario``      map a model id to a scenario (or set the default)

Every request is appended to a JSONL file (``--log``) and kept in memory.
Authorization values are never logged, only whether a credential was present.
"""

from __future__ import annotations

import argparse
import json
import sys
import threading
import time
import uuid
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SCENARIOS = ("plain", "slow-stream", "drop", "ask-user", "error")
MODEL_PREFIX = "scenario/"

DEFAULT_TEXT = "Scripted test reply from the Open WebUI fake provider."
TOOL_RESULT_TEXT = "The scripted provider received the tool result and finished."

DEFAULT_CONFIG = {
    "default_scenario": "plain",
    "model_scenarios": {},
    "text": DEFAULT_TEXT,
    "chunk_count": 6,
    "slow_first_token_delay_s": 15.0,
    "slow_chunk_delay_s": 0.5,
    "drop_after_chunks": 2,
    "error_status": 500,
    "ask_user_question_count": 1,
    "ask_user_text": TOOL_RESULT_TEXT,
    "require_ask_user_tool": True,
}

ASK_USER_OPTIONS = [
    {"label": "First option", "description": "Recommended choice for the scripted test."},
    {"label": "Second option", "description": "Alternative choice for the scripted test."},
]

REDACTED_HEADERS = ("authorization", "cookie", "proxy-authorization", "x-api-key", "api-key")


class ProviderState:
    def __init__(self, log_path):
        self.lock = threading.Lock()
        self.requests = []
        self.config = json.loads(json.dumps(DEFAULT_CONFIG))
        self.log_path = log_path
        self.started_at = time.time()

    def snapshot_config(self):
        with self.lock:
            return json.loads(json.dumps(self.config))

    def merge_config(self, update):
        if not isinstance(update, dict):
            raise ValueError("configuration must be a JSON object")
        with self.lock:
            for key, value in update.items():
                if key == "model_scenarios":
                    if not isinstance(value, dict):
                        raise ValueError("model_scenarios must be an object")
                    self.config["model_scenarios"].update(
                        {str(model): scenario for model, scenario in value.items()}
                    )
                elif key in DEFAULT_CONFIG:
                    self.config[key] = value
                else:
                    raise ValueError(f"unknown configuration key: {key}")
            return json.loads(json.dumps(self.config))

    def get_config(self):
        with self.lock:
            return json.loads(json.dumps(self.config))

    def reset(self):
        with self.lock:
            self.requests = []
            self.config = json.loads(json.dumps(DEFAULT_CONFIG))
            if self.log_path:
                try:
                    with open(self.log_path, "w", encoding="utf-8"):
                        pass
                except OSError as exc:
                    print(f"provider: cannot truncate request log: {exc}", file=sys.stderr)

    def append(self, entry):
        with self.lock:
            self.requests.append(entry)
            if not self.log_path:
                self.requests = self.requests[-5000:]
                return
            try:
                with open(self.log_path, "a", encoding="utf-8") as handle:
                    handle.write(json.dumps(entry, sort_keys=True) + "\n")
            except OSError as exc:  # keep serving even if the log volume is gone
                print(f"provider: cannot write request log: {exc}", file=sys.stderr)


def redacted_headers(headers):
    result = {}
    for name, value in headers.items():
        lowered = name.lower()
        if lowered in REDACTED_HEADERS:
            result[name] = "<redacted>"
        else:
            result[name] = value
    return result


def resolve_scenario(state, model):
    config = state.get_config()
    mapped = config["model_scenarios"].get(model)
    if mapped in SCENARIOS:
        return mapped
    candidate = model.rsplit("/", 1)[-1] if model else ""
    if candidate in SCENARIOS:
        return candidate
    if model in SCENARIOS:
        return model
    return config["default_scenario"]


def has_ask_user_tool(body):
    for tool in body.get("tools") or []:
        if not isinstance(tool, dict):
            continue
        function = tool.get("function")
        if isinstance(function, dict) and function.get("name") == "ask_user":
            return True
    return False


def has_tool_result(messages):
    for message in messages or []:
        if not isinstance(message, dict):
            continue
        if message.get("role") == "tool":
            return True
        content = message.get("content")
        if isinstance(content, list):
            for part in content:
                if isinstance(part, dict) and part.get("type") in (
                    "function_call_output",
                    "tool_result",
                ):
                    return True
    return False


def ask_user_arguments(config):
    count = config.get("ask_user_question_count", 1)
    try:
        count = max(1, min(3, int(count)))
    except (TypeError, ValueError):
        count = 1
    questions = []
    for index in range(count):
        questions.append(
            {
                "id": f"q{index + 1}",
                "header": f"Test question {index + 1}",
                "question": (
                    "The scripted provider is asking a test question. "
                    "Which option should the test choose?"
                ),
                "options": [dict(option) for option in ASK_USER_OPTIONS],
                "allow_other": True,
            }
        )
    return {
        "questions": questions,
        "allow_other": True,
        "timeout_ms": 120000,
    }


def split_text(text, chunk_count):
    words = text.split(" ")
    if chunk_count < 1:
        chunk_count = 1
    chunks = []
    for index in range(chunk_count):
        start = (index * len(words)) // chunk_count
        end = ((index + 1) * len(words)) // chunk_count
        part = " ".join(words[start:end])
        if part:
            chunks.append(part + (" " if index < chunk_count - 1 else ""))
    return chunks or [text]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "owui-test-provider/1.0"

    # -- plumbing ---------------------------------------------------------
    @property
    def state(self):
        return self.server.state

    def log_message(self, fmt, *args):  # keep stderr quiet; requests land in JSONL
        return

    def read_body(self):
        length = self.headers.get("Content-Length")
        if not length:
            return b""
        try:
            length = int(length)
        except ValueError:
            return b""
        return self.rfile.read(length) if length > 0 else b""

    def send_json(self, status, payload):
        body = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    # -- routing ----------------------------------------------------------
    def do_GET(self):
        path = self.path.split("?", 1)[0]
        if path == "/health":
            self.send_json(200, {"status": "ok", "uptime_s": round(time.time() - self.state.started_at, 3)})
        elif path == "/v1/models":
            self.log_request_entry("GET", path, None)
            self.send_json(200, {"object": "list", "data": models_payload()})
        elif path == "/__control/requests":
            self.send_control_requests()
        elif path == "/__control/config":
            self.send_json(200, self.state.snapshot_config())
        elif path == "/__control/state":
            with self.state.lock:
                count = len(self.state.requests)
            self.send_json(200, {"request_count": count, "config": self.state.snapshot_config()})
        else:
            self.send_json(404, {"error": {"message": f"unknown path {path}"}})

    def do_POST(self):
        path = self.path.split("?", 1)[0]
        raw = self.read_body()
        try:
            body = json.loads(raw) if raw else {}
        except json.JSONDecodeError:
            self.send_json(400, {"error": {"message": "request body is not JSON"}})
            return
        if path in ("/v1/chat/completions", "/v1/completions"):
            self.handle_completion(path, body)
        elif path == "/v1/embeddings":
            self.log_request_entry("POST", path, body)
            self.handle_embeddings(body)
        elif path == "/__control/reset":
            self.state.reset()
            self.send_json(200, {"status": "reset"})
        elif path == "/__control/config":
            try:
                config = self.state.merge_config(body)
            except ValueError as exc:
                self.send_json(400, {"error": {"message": str(exc)}})
                return
            self.send_json(200, config)
        elif path == "/__control/scenario":
            self.handle_control_scenario(body)
        else:
            self.send_json(404, {"error": {"message": f"unknown path {path}"}})

    def do_DELETE(self):
        # OpenAI clients sometimes probe; answer cleanly instead of a stack trace.
        self.read_body()
        self.send_json(404, {"error": {"message": "unsupported method"}})

    def send_control_requests(self):
        since = 0
        if "?" in self.path:
            query = self.path.split("?", 1)[1]
            for pair in query.split("&"):
                key, _, value = pair.partition("=")
                if key == "since":
                    try:
                        since = int(value)
                    except ValueError:
                        since = 0
        with self.state.lock:
            entries = self.state.requests[since:]
            total = len(self.state.requests)
        self.send_json(200, {"total": total, "since": since, "requests": entries})

    def handle_control_scenario(self, body):
        default = body.get("default")
        mapping = body.get("model_scenarios")
        update = {}
        if default is not None:
            if default not in SCENARIOS:
                self.send_json(400, {"error": {"message": f"unknown scenario {default}"}})
                return
            update["default_scenario"] = default
        if mapping is not None:
            update["model_scenarios"] = mapping
        if not update:
            self.send_json(400, {"error": {"message": "expected default and/or model_scenarios"}})
            return
        self.send_json(200, self.state.merge_config(update))

    # -- request log ------------------------------------------------------
    def log_request_entry(self, method, path, body, extra=None):
        entry = {
            "ts": round(time.time(), 3),
            "method": method,
            "path": path,
            "headers": redacted_headers(self.headers),
            "body": body,
        }
        if extra:
            entry.update(extra)
        self.state.append(entry)
        return entry

    # -- OpenAI surfaces --------------------------------------------------
    def handle_embeddings(self, body):
        inputs = body.get("input")
        if isinstance(inputs, str):
            inputs = [inputs]
        if not isinstance(inputs, list):
            inputs = [""]
        data = []
        for index, item in enumerate(inputs):
            seed = zlib.crc32(str(item).encode("utf-8")) % 1000
            vector = [round(((seed + offset) % 97) / 97.0, 6) for offset in range(1536)]
            data.append({"object": "embedding", "index": index, "embedding": vector})
        self.send_json(
            200,
            {
                "object": "list",
                "data": data,
                "model": body.get("model") or MODEL_PREFIX + "embeddings",
                "usage": {"prompt_tokens": len(inputs), "total_tokens": len(inputs)},
            },
        )

    def handle_completion(self, path, body):
        model = body.get("model") or ""
        scenario = resolve_scenario(self.state, model)
        stream = bool(body.get("stream"))
        config = self.state.get_config()
        messages = body.get("messages") or []

        if scenario == "ask-user" and has_tool_result(messages):
            # Open WebUI sends the tool result back; answer instead of looping.
            scenario = "plain"
            text_override = config["ask_user_text"]
        else:
            text_override = None

        extra = {"model": model, "scenario": scenario}
        if scenario == "ask-user":
            extra["ask_user_tool_offered"] = has_ask_user_tool(body)
        self.log_request_entry("POST", path, body, extra)

        if scenario == "ask-user" and config.get("require_ask_user_tool", True):
            if not has_ask_user_tool(body):
                message = (
                    "scenario/ask-user received a request without the ask_user tool. "
                    "Open WebUI did not offer its built-in ask_user tool to the provider; "
                    "check builtin tools / session_id / function_calling settings."
                )
                print(f"provider: ERROR: {message}", file=sys.stderr, flush=True)
                self.send_json(
                    500,
                    {
                        "error": {
                            "message": message,
                            "type": "test_provider_ask_user_not_offered",
                        }
                    },
                )
                return

        if scenario == "error":
            status = int(config.get("error_status") or 500)
            self.send_json(
                status,
                {
                    "error": {
                        "message": "scripted provider error",
                        "type": "test_provider_error",
                        "code": status,
                    }
                },
            )
            return

        text = text_override or config.get("text") or DEFAULT_TEXT
        if stream:
            self.stream_completion(model, scenario, text, config)
        else:
            self.json_completion(model, scenario, text, config)

    def json_completion(self, model, scenario, text, config):
        created = int(time.time())
        completion_id = f"chatcmpl-test-{uuid.uuid4().hex[:16]}"
        message = {"role": "assistant", "content": text}
        finish_reason = "stop"
        if scenario == "slow-stream":
            time.sleep(float(config.get("slow_first_token_delay_s") or 0))
        if scenario == "ask-user":
            arguments = ask_user_arguments(config)
            call_id = f"call_test_{uuid.uuid4().hex[:12]}"
            message = {
                "role": "assistant",
                "content": None,
                "tool_calls": [
                    {
                        "id": call_id,
                        "type": "function",
                        "function": {
                            "name": "ask_user",
                            "arguments": json.dumps(arguments),
                        },
                    }
                ],
            }
            finish_reason = "tool_calls"
        self.send_json(
            200,
            {
                "id": completion_id,
                "object": "chat.completion",
                "created": created,
                "model": model,
                "choices": [
                    {
                        "index": 0,
                        "message": message,
                        "finish_reason": finish_reason,
                    }
                ],
                "usage": {
                    "prompt_tokens": 1,
                    "completion_tokens": max(1, len(text.split())),
                    "total_tokens": 2 + max(1, len(text.split())),
                },
            },
        )

    def start_sse(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "close")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()

    def write_sse(self, payload):
        data = b"data: " + json.dumps(payload).encode("utf-8") + b"\n\n"
        self.wfile.write(f"{len(data):X}\r\n".encode("ascii") + data + b"\r\n")
        self.wfile.flush()

    def write_raw_chunk(self, data):
        self.wfile.write(f"{len(data):X}\r\n".encode("ascii") + data + b"\r\n")
        self.wfile.flush()

    def finish_sse(self):
        data = b"data: [DONE]\n\n"
        self.wfile.write(f"{len(data):X}\r\n".encode("ascii") + data + b"\r\n")
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def chunk_payload(self, completion_id, created, model, delta, finish_reason=None):
        return {
            "id": completion_id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [
                {
                    "index": 0,
                    "delta": delta,
                    "finish_reason": finish_reason,
                }
            ],
        }

    def abort_stream(self):
        """Close the HTTP body in the middle of a chunked response."""
        try:
            self.wfile.write(f"{64:X}\r\n".encode("ascii"))
            self.wfile.write(b'data: {"id":"truncated')
            self.wfile.flush()
        except OSError:
            pass
        self.close_connection = True
        try:
            self.connection.close()
        except OSError:
            pass

    def stream_completion(self, model, scenario, text, config):
        created = int(time.time())
        completion_id = f"chatcmpl-test-{uuid.uuid4().hex[:16]}"
        self.start_sse()

        first_delay = 0.0
        chunk_delay = 0.0
        if scenario == "slow-stream":
            first_delay = float(config.get("slow_first_token_delay_s") or 0)
            chunk_delay = float(config.get("slow_chunk_delay_s") or 0)
        if first_delay > 0:
            time.sleep(first_delay)

        self.write_sse(self.chunk_payload(completion_id, created, model, {"role": "assistant", "content": ""}))

        if scenario == "ask-user":
            arguments = ask_user_arguments(config)
            call_id = f"call_test_{uuid.uuid4().hex[:12]}"
            delta = {
                "tool_calls": [
                    {
                        "index": 0,
                        "id": call_id,
                        "type": "function",
                        "function": {
                            "name": "ask_user",
                            "arguments": json.dumps(arguments),
                        },
                    }
                ]
            }
            self.write_sse(self.chunk_payload(completion_id, created, model, delta))
            self.write_sse(
                self.chunk_payload(completion_id, created, model, {}, finish_reason="tool_calls")
            )
            self.finish_sse()
            return

        chunks = split_text(text, int(config.get("chunk_count") or 1))
        drop_after = int(config.get("drop_after_chunks") or 0)
        for index, chunk in enumerate(chunks):
            if scenario == "drop" and index >= drop_after:
                self.abort_stream()
                return
            if chunk_delay > 0:
                time.sleep(chunk_delay)
            self.write_sse(self.chunk_payload(completion_id, created, model, {"content": chunk}))

        self.write_sse(self.chunk_payload(completion_id, created, model, {}, finish_reason="stop"))
        self.finish_sse()


def models_payload():
    created = int(time.time())
    data = [
        {
            "id": MODEL_PREFIX + scenario,
            "object": "model",
            "created": created,
            "owned_by": "owui-test",
            "name": MODEL_PREFIX + scenario,
        }
        for scenario in SCENARIOS
    ]
    data.append(
        {
            "id": "owui-test-default",
            "object": "model",
            "created": created,
            "owned_by": "owui-test",
            "name": "owui-test-default",
        }
    )
    return data


def build_server(host, port, state):
    server = ThreadingHTTPServer((host, port), Handler)
    server.daemon_threads = True
    server.state = state
    return server


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=9000)
    parser.add_argument("--log", default="", help="JSONL request log path")
    args = parser.parse_args(argv)

    state = ProviderState(args.log)
    server = build_server(args.host, args.port, state)
    print(
        f"provider: listening on http://{args.host}:{args.port} "
        f"(models: {', '.join(MODEL_PREFIX + s for s in SCENARIOS)})",
        flush=True,
    )
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
