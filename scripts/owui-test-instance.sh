#!/usr/bin/env bash
# Managed Open WebUI test instance for integration tests.
#
# Runs a pinned Open WebUI container next to the scripted OpenAI-compatible
# provider (scripts/test-openai-provider.py) inside one throwaway Podman pod.
# No model inference, no external provider credentials and no host state are
# used: the admin account, API key and database live in a disposable volume.
#
# Run this from the host/sandbox where the Podman socket lives. It does not work
# from inside the CI build container, which has no Podman socket.
#
# Usage:
#   scripts/owui-test-instance.sh start        # pod up, wait for health, bootstrap, write env file
#   scripts/owui-test-instance.sh smoke        # provider + end-to-end checks against the instance
#   scripts/owui-test-instance.sh env          # print the env file path
#   scripts/owui-test-instance.sh status       # pod/volume state
#   scripts/owui-test-instance.sh stop         # remove this harness's pod and volume only
#   scripts/owui-test-instance.sh start --smoke
#
# Environment overrides:
#   OWUI_TEST_STATE_DIR   state/env directory (default: <repo>/.owui-test)
#   OWUI_TEST_OWUI_IMAGE  Open WebUI image reference (default: pinned digest below)
#   OWUI_TEST_PROVIDER_IMAGE  provider base image (default: pinned digest below)

set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
provider_script="$repo_root/scripts/test-openai-provider.py"

# Pinned at Open WebUI v0.14.3. The digest is the multi-arch index digest; Podman
# selects linux/amd64 (manifest sha256:ae2ef439620b3f3b1feeddcbf2ef153710788b7a0092b97095358518bff0851f)
# or linux/arm64 on the test host.
OWUI_IMAGE="${OWUI_TEST_OWUI_IMAGE:-ghcr.io/open-webui/open-webui@sha256:49abb55aed2a250949a39c37078a997b8ab3df6a4dee1affc3e52f706349d076}"
OWUI_VERSION="0.14.3"
PROVIDER_IMAGE="${OWUI_TEST_PROVIDER_IMAGE:-docker.io/library/python:3.12-slim@sha256:4a68d3169325c47e1bafbb86425220f03fbdff6f079a419e8d39407183288217}"
PROVIDER_PORT=9000
OWUI_PORT=8080

TEST_EMAIL="owui-test@example.invalid"
TEST_NAME="Open WebUI Test"
# Fixed synthetic secrets: they only protect a disposable local test instance.
TEST_PASSWORD="owui-test-password-1"
TEST_SECRET_KEY="owui-test-secret-key-0000000000000000000000000000000000000000000000000000"

state_dir="${OWUI_TEST_STATE_DIR:-$repo_root/.owui-test}"

# Published ports bind here. Podman runs on the host, so when this harness itself
# runs inside a container (for example the agent sandbox) the host's loopback is
# not reachable; the harness resolves a working address after start.
bind_address="${OWUI_TEST_BIND_ADDRESS:-0.0.0.0}"

log() { printf '%s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

require_cmd() {
    command -v "$1" >/dev/null 2>&1 || die "missing required command: $1"
}

require_tools() {
    require_cmd podman
    require_cmd curl
    require_cmd python3
}

instance_file="$state_dir/instance"
env_file="$state_dir/env.sh"

instance_id() {
    [ -f "$instance_file" ] || return 1
    tr -d '[:space:]' <"$instance_file"
}

pod_name() { printf 'owui-test-%s' "$1"; }
volume_name() { printf 'owui-test-data-%s' "$1"; }

json_get() { # json_get <json> <dotted.path>
    python3 - "$1" "$2" <<'PY'
import json
import sys

data = json.loads(sys.argv[1])
for part in sys.argv[2].split('.'):
    if part == '':
        continue
    if isinstance(data, list):
        data = data[int(part)]
    elif isinstance(data, dict):
        data = data.get(part)
    else:
        data = None
    if data is None:
        break
if data is None:
    print('')
elif isinstance(data, str):
    print(data)
else:
    print(json.dumps(data))
PY
}

pick_port() {
    python3 - <<'PY'
import socket

sock = socket.socket()
sock.bind(('127.0.0.1', 0))
print(sock.getsockname()[1])
sock.close()
PY
}

resolve_reachable_base() { # resolve_reachable_base <port> <timeout> <label>
    local port="$1" timeout="$2" label="$3" host base deadline
    deadline=$((SECONDS + timeout))
    while [ "$SECONDS" -lt "$deadline" ]; do
        for host in 127.0.0.1 host.containers.internal host.docker.internal "${OWUI_TEST_HOST:-}"; do
            [ -n "$host" ] || continue
            base="http://$host:$port"
            if curl -fsS --max-time 3 "$base/health" >/dev/null 2>&1; then
                printf '%s' "$base"
                return 0
            fi
        done
        sleep 1
    done
    die "$label did not become ready on port $port within ${timeout}s (set OWUI_TEST_HOST?)"
}

load_env_file() {
    [ -f "$env_file" ] || die "no env file; run 'start' first ($env_file)"
    set -a
    # shellcheck source=/dev/null
    . "$env_file"
    set +a
}

provider_control() { # provider_control <method> <path> [json]
    local method="$1" path="$2" body="${3:-}"
    if [ -n "$body" ]; then
        curl -fsS -X "$method" -H 'Content-Type: application/json' -d "$body" "$OWUI_TEST_PROVIDER_URL$path"
    else
        curl -fsS -X "$method" "$OWUI_TEST_PROVIDER_URL$path"
    fi
}

bootstrap() { # bootstrap <base-url>
    local base="$1" signup signin token api_key models model_ids scenario_models created=()

    signup="$(curl -sS -w '\n%{http_code}' -X POST "$base/api/v1/auths/signup" \
        -H 'Content-Type: application/json' \
        -d "{\"name\":\"$TEST_NAME\",\"email\":\"$TEST_EMAIL\",\"password\":\"$TEST_PASSWORD\"}")"
    local signup_code="${signup##*$'\n'}"
    local signup_body="${signup%$'\n'*}"
    if [ "$signup_code" = "200" ] || [ "$signup_code" = "201" ]; then
        token="$(json_get "$signup_body" token)"
    else
        signin="$(curl -sS -w '\n%{http_code}' -X POST "$base/api/v1/auths/signin" \
            -H 'Content-Type: application/json' \
            -d "{\"email\":\"$TEST_EMAIL\",\"password\":\"$TEST_PASSWORD\"}")"
        local signin_code="${signin##*$'\n'}"
        local signin_body="${signin%$'\n'*}"
        [ "$signin_code" = "200" ] || die "sign in failed (HTTP $signin_code): $signin_body"
        token="$(json_get "$signin_body" token)"
    fi
    [ -n "$token" ] || die "no session token from signup/signin"

    api_key="$(curl -sS -X POST "$base/api/v1/auths/api_key" \
        -H "Authorization: Bearer $token" -H 'Content-Type: application/json' -d '{}' \
        | python3 -c 'import json,sys; print(json.load(sys.stdin).get("api_key", ""))')"
    [ -n "$api_key" ] || die "Open WebUI did not return an API key (is ENABLE_API_KEYS=true?)"

    models="$(curl -sS "$base/api/models" -H "Authorization: Bearer $api_key")"
    model_ids="$(printf '%s' "$models" | python3 -c 'import json,sys; print(" ".join(m.get("id","") for m in json.load(sys.stdin).get("data", [])))')"
    scenario_models="$model_ids"
    log "models visible to the test account: $scenario_models"

    # Create explicit workspace model entries so the scenarios carry a pinned
    # builtin-tools configuration instead of relying on defaults. Open WebUI
    # exposes ask_user through meta.builtinTools.user_input; the capability
    # gate is meta.capabilities.builtin_tools.
    local -a model_list=()
    read -r -a model_list <<<"$model_ids"
    local scenario base_id payload response code
    for scenario in plain slow-stream drop ask-user error; do
        base_id="$(printf '%s\n' "${model_list[@]}" | grep -E "(^|/)scenario/${scenario}\$" | head -1 || true)"
        base_id="${base_id:-scenario/$scenario}"
        payload="$(python3 - "$scenario" "$base_id" <<'PY'
import json
import sys

scenario, base_id = sys.argv[1], sys.argv[2]
print(json.dumps({
    "id": f"test/{scenario}",
    "name": f"OWUI test {scenario}",
    "base_model_id": base_id,
    "meta": {
        "description": f"Scripted provider scenario: {scenario}",
        "capabilities": {"builtin_tools": True, "citations": True},
        "builtinTools": {"user_input": True},
    },
    "params": {},
    "is_active": True,
}))
PY
)"
        response="$(curl -sS -w '\n%{http_code}' -X POST "$base/api/v1/models/create" \
            -H "Authorization: Bearer $api_key" -H 'Content-Type: application/json' -d "$payload")"
        code="${response##*$'\n'}"
        if [ "$code" = "200" ] || [ "$code" = "201" ]; then
            created+=("test/$scenario")
        elif grep -q 'already\|TAKEN' <<<"${response%$'\n'*}"; then
            created+=("test/$scenario")
        else
            log "warning: could not create workspace model test/$scenario (HTTP $code): ${response%$'\n'*}"
        fi
    done

    OWUI_TEST_API_KEY="$api_key"
    OWUI_TEST_MODELS="${created[*]:-test/plain}"
}

start() {
    require_tools
    [ -f "$provider_script" ] || die "missing provider script: $provider_script"

    local existing
    if existing="$(instance_id 2>/dev/null)" && [ -n "$existing" ] && podman pod exists "$(pod_name "$existing")"; then
        log "already running: pod $(pod_name "$existing")"
        [ -f "$env_file" ] && log "env file: $env_file"
        return 0
    fi

    mkdir -p "$state_dir"
    chmod 700 "$state_dir"
    local instance pod volume owui_port provider_port
    instance="$(python3 -c 'import uuid; print(uuid.uuid4().hex[:8])')"
    pod="$(pod_name "$instance")"
    volume="$(volume_name "$instance")"
    owui_port="$(pick_port)"
    provider_port="$(pick_port)"
    while [ "$provider_port" = "$owui_port" ]; do
        provider_port="$(pick_port)"
    done

    printf '%s\n' "$instance" >"$instance_file"
    : >"$state_dir/provider.jsonl"

    cleanup_on_error() {
        log "start failed; removing incomplete harness resources"
        podman pod rm -f "$pod" >/dev/null 2>&1 || true
        podman volume rm -f "$volume" >/dev/null 2>&1 || true
        rm -f "$instance_file" "$env_file"
    }
    trap cleanup_on_error ERR

    log "creating pod $pod (OWUI port $owui_port, provider port $provider_port, bind $bind_address)"
    podman pod create --name "$pod" \
        --label "owui-test-harness=$instance" \
        -p "$bind_address:$owui_port:$OWUI_PORT" \
        -p "$bind_address:$provider_port:$PROVIDER_PORT" >/dev/null
    podman volume create "$volume" --label "owui-test-harness=$instance" >/dev/null

    log "starting scripted provider from $provider_script"
    podman run -d --pod "$pod" --name "$pod-provider" \
        --label "owui-test-harness=$instance" \
        -v "$provider_script:/opt/test-openai-provider.py:ro,Z" \
        -v "$state_dir/provider.jsonl:/var/log/owui-test-provider.jsonl:Z" \
        --entrypoint python3 "$PROVIDER_IMAGE" \
        -u /opt/test-openai-provider.py --host 0.0.0.0 --port "$PROVIDER_PORT" \
        --log /var/log/owui-test-provider.jsonl >/dev/null

    local provider_base owui_base
    provider_base="$(resolve_reachable_base "$provider_port" 60 "scripted provider")"
    log "scripted provider ready at $provider_base"

    log "starting Open WebUI $OWUI_VERSION"
    podman run -d --pod "$pod" --name "$pod-owui" \
        --label "owui-test-harness=$instance" \
        -v "$volume:/app/backend/data:Z" \
        -e WEBUI_SECRET_KEY="$TEST_SECRET_KEY" \
        -e WEBUI_AUTH=true \
        -e ENABLE_SIGNUP=true \
        -e ENABLE_LOGIN_FORM=true \
        -e ENABLE_API_KEYS=true \
        -e ENABLE_OPENAI_API=true \
        -e ENABLE_OLLAMA_API=false \
        -e OPENAI_API_BASE_URL="http://127.0.0.1:$PROVIDER_PORT/v1" \
        -e OPENAI_API_BASE_URLS="http://127.0.0.1:$PROVIDER_PORT/v1" \
        -e OPENAI_API_KEY=test \
        -e ENABLE_OPENAI_API_PASSTHROUGH=false \
        -e ENABLE_VERSION_UPDATE_CHECK=false \
        -e ANONYMIZED_TELEMETRY=false \
        -e DO_NOT_TRACK=true \
        -e RAG_EMBEDDING_ENGINE=openai \
        -e RAG_OPENAI_API_BASE_URL="http://127.0.0.1:$PROVIDER_PORT/v1" \
        -e RAG_OPENAI_API_KEY=test \
        -e OFFLINE_MODE=true \
        "$OWUI_IMAGE" >/dev/null

    log "waiting for Open WebUI health on port $owui_port"
    owui_base="$(resolve_reachable_base "$owui_port" 240 "Open WebUI")"
    log "Open WebUI ready at $owui_base"

    log "bootstrapping synthetic admin, API key and scenario models"
    bootstrap "$owui_base"

    cat >"$env_file" <<EOF
# Generated by scripts/owui-test-instance.sh for one disposable test instance.
# Source it; the credentials are synthetic and only valid for this pod.
OWUI_TEST_INSTANCE=$instance
OWUI_TEST_POD=$pod
OWUI_TEST_VOLUME=$volume
OWUI_TEST_STATE_DIR=$state_dir
OWUI_TEST_IMAGE=$OWUI_IMAGE
OWUI_TEST_VERSION=$OWUI_VERSION
# Reachable from the sandbox/host that ran 'start'.
OWUI_TEST_URL=$owui_base
# Same instance as seen from inside the CI build container.
OWUI_TEST_CONTAINER_URL=http://host.containers.internal:$owui_port
OWUI_TEST_PROVIDER_URL=$provider_base
OWUI_TEST_PROVIDER_LOG=$state_dir/provider.jsonl
OWUI_TEST_EMAIL=$TEST_EMAIL
OWUI_TEST_PASSWORD=$TEST_PASSWORD
OWUI_TEST_API_KEY=$OWUI_TEST_API_KEY
OWUI_TEST_MODEL_PLAIN=test/plain
OWUI_TEST_MODEL_SLOW=test/slow-stream
OWUI_TEST_MODEL_DROP=test/drop
OWUI_TEST_MODEL_ASK_USER=test/ask-user
OWUI_TEST_MODEL_ERROR=test/error
OWUI_TEST_SCENARIO_MODELS="$OWUI_TEST_MODELS"
EOF
    chmod 600 "$env_file"
    trap - ERR
    log "ready; env file: $env_file"
}

stop() {
    require_cmd podman
    local instance pod volume
    instance="$(instance_id 2>/dev/null || true)"
    if [ -z "$instance" ]; then
        log "no instance recorded in $state_dir; nothing to stop"
        rm -f "$env_file"
        return 0
    fi
    pod="$(pod_name "$instance")"
    volume="$(volume_name "$instance")"
    if podman pod exists "$pod"; then
        log "removing pod $pod"
        podman pod rm -f "$pod" >/dev/null
    fi
    if podman volume exists "$volume"; then
        log "removing volume $volume"
        podman volume rm -f "$volume" >/dev/null
    fi
    rm -f "$env_file" "$instance_file"
    log "stopped instance $instance"
}

status() {
    require_cmd podman
    local instance
    if instance="$(instance_id 2>/dev/null)" && [ -n "$instance" ]; then
        podman pod exists "$(pod_name "$instance")" && podman pod ps --filter "name=$(pod_name "$instance")" || true
        podman volume exists "$(volume_name "$instance")" && podman volume ls --filter "name=$(volume_name "$instance")" || true
        [ -f "$env_file" ] && log "env file: $env_file"
    else
        log "no test instance is recorded"
    fi
    return 0
}

smoke() {
    require_tools
    load_env_file
    local failures=0
    check() { # check <description> <command...>
        local description="$1"
        shift
        if "$@" >/dev/null 2>&1; then
            log "PASS  $description"
        else
            log "FAIL  $description"
            failures=$((failures + 1))
        fi
    }

    log "provider standalone: $OWUI_TEST_PROVIDER_URL"
    provider_models_ok() {
        local out
        out="$(curl -fsS "$OWUI_TEST_PROVIDER_URL/v1/models")" || return 1
        grep -q 'scenario/ask-user' <<<"$out"
    }
    provider_plain_ok() {
        local out
        out="$(curl -fsS -X POST "$OWUI_TEST_PROVIDER_URL/v1/chat/completions" \
            -H 'Content-Type: application/json' \
            -d '{"model":"scenario/plain","messages":[{"role":"user","content":"ping"}],"stream":false}')" || return 1
        grep -q 'Scripted test reply' <<<"$out"
    }
    provider_sse_ok() {
        local out
        out="$(curl -fsSN -X POST "$OWUI_TEST_PROVIDER_URL/v1/chat/completions" \
            -H 'Content-Type: application/json' \
            -d '{"model":"scenario/plain","messages":[{"role":"user","content":"ping"}],"stream":true}')" || return 1
        grep -q '\[DONE\]' <<<"$out"
    }
    provider_ask_user_ok() {
        local out
        out="$(curl -fsSN -X POST "$OWUI_TEST_PROVIDER_URL/v1/chat/completions" \
            -H 'Content-Type: application/json' \
            -d '{"model":"scenario/ask-user","messages":[{"role":"user","content":"ping"}],"stream":true,"tools":[{"type":"function","function":{"name":"ask_user"}}]}')" || return 1
        grep -q 'ask_user' <<<"$out"
    }
    provider_ask_user_rejected_ok() {
        local code
        code="$(curl -s -o /dev/null -w '%{http_code}' -X POST "$OWUI_TEST_PROVIDER_URL/v1/chat/completions" \
            -H 'Content-Type: application/json' \
            -d '{"model":"scenario/ask-user","messages":[{"role":"user","content":"ping"}],"stream":true}')"
        [ "$code" = "500" ]
    }
    provider_drop_ok() {
        ! curl -fsSN -X POST "$OWUI_TEST_PROVIDER_URL/v1/chat/completions" \
            -H 'Content-Type: application/json' \
            -d '{"model":"scenario/drop","messages":[{"role":"user","content":"ping"}],"stream":true}' >/dev/null 2>&1
    }
    owui_models_ok() {
        local out
        out="$(curl -fsS "$OWUI_TEST_URL/api/models" -H "Authorization: Bearer $OWUI_TEST_API_KEY")" || return 1
        grep -q 'test/plain' <<<"$out"
    }

    check "provider /health" curl -fsS "$OWUI_TEST_PROVIDER_URL/health"
    check "provider /v1/models lists scenarios" provider_models_ok
    check "provider plain non-stream" provider_plain_ok
    check "provider plain SSE terminates with [DONE]" provider_sse_ok
    check "provider asks ask_user when offered" provider_ask_user_ok
    check "provider rejects ask_user when tools are missing" provider_ask_user_rejected_ok
    check "provider aborts a stream mid-body" provider_drop_ok

    log "Open WebUI end to end: $OWUI_TEST_URL"
    check "Open WebUI /health" curl -fsS "$OWUI_TEST_URL/health"
    check "Open WebUI lists the scripted models" owui_models_ok

    provider_control POST /__control/reset >/dev/null || log "warning: provider reset failed"

    local body response content
    body="$(python3 - "$OWUI_TEST_MODEL_PLAIN" <<'PY'
import json
import sys

print(json.dumps({
    "model": sys.argv[1],
    "messages": [{"role": "user", "content": "Say hello in one short sentence."}],
    "stream": False,
}))
PY
)"
    response="$(curl -sS --max-time 120 -X POST "$OWUI_TEST_URL/api/chat/completions" \
        -H "Authorization: Bearer $OWUI_TEST_API_KEY" -H 'Content-Type: application/json' -d "$body")"
    content="$(printf '%s' "$response" | python3 -c 'import json,sys; d=json.load(sys.stdin); c=d.get("choices",[{}])[0].get("message",{}).get("content") if isinstance(d.get("choices"), list) else None; print(c or "")' 2>/dev/null || true)"
    if grep -q 'Scripted test reply' <<<"$content"; then
        log "PASS  Open WebUI forwards a plain completion"
    else
        log "FAIL  Open WebUI forwards a plain completion (response: ${response:0:400})"
        failures=$((failures + 1))
    fi

    # Chat-backed background run: Open WebUI 0.14 acknowledges the turn with
    # run_ids and writes the reply into the stored chat (the path the native
    # client actually uses).
    local chat_id assistant_id
    read -r chat_id assistant_id < <(python3 - <<'PY'
import uuid

print(uuid.uuid4(), uuid.uuid4())
PY
)
    body="$(python3 - "$OWUI_TEST_MODEL_PLAIN" "$chat_id" <<'PY'
import json
import sys

print(json.dumps({
    "chat": {
        "id": sys.argv[2],
        "title": "New Chat",
        "models": [sys.argv[1]],
        "params": {},
        "history": {"messages": {}, "currentId": None},
        "tags": [],
        "files": [],
    },
    "folder_id": None,
}))
PY
)"
    local created_chat=""
    created_chat="$(curl -sS --max-time 30 -X POST "$OWUI_TEST_URL/api/v1/chats/new" \
        -H "Authorization: Bearer $OWUI_TEST_API_KEY" -H 'Content-Type: application/json' \
        -d "$body" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id", ""))' 2>/dev/null || true)"
    if [ -n "$created_chat" ]; then
        body="$(python3 - "$OWUI_TEST_MODEL_PLAIN" "$created_chat" "$assistant_id" <<'PY'
import json
import sys

print(json.dumps({
    "model": sys.argv[1],
    "messages": [{"role": "user", "content": "Stored chat smoke turn."}],
    "chat_id": sys.argv[2],
    "id": sys.argv[3],
    "session_id": "owui-test-smoke-chat",
    "stream": True,
}))
PY
)"
        curl -sS --max-time 60 -X POST "$OWUI_TEST_URL/api/chat/completions" \
            -H "Authorization: Bearer $OWUI_TEST_API_KEY" -H 'Content-Type: application/json' \
            -d "$body" -o "$state_dir/smoke-chat-ack.json" || true
        local waited=0 done_flag="" stored=""
        while [ "$waited" -lt 60 ]; do
            stored="$(curl -sS --max-time 15 "$OWUI_TEST_URL/api/v1/chats/$created_chat" \
                -H "Authorization: Bearer $OWUI_TEST_API_KEY" || true)"
            done_flag="$(printf '%s' "$stored" | python3 -c '
import json
import sys

try:
    data = json.load(sys.stdin)
except json.JSONDecodeError:
    print("")
    raise SystemExit(0)
messages = (((data.get("chat") or {}).get("history") or {}).get("messages") or {})
print("done" if any(message.get("done") for message in messages.values()) else "")
' 2>/dev/null || true)"
            [ "$done_flag" = "done" ] && break
            sleep 2
            waited=$((waited + 2))
        done
        if [ "$done_flag" = "done" ] && grep -q 'Scripted test reply' <<<"$stored"; then
            log "PASS  chat-backed background run persists the reply (chat $created_chat)"
        else
            log "FAIL  chat-backed background run did not persist the reply (chat $created_chat)"
            failures=$((failures + 1))
        fi
    else
        log "FAIL  could not create a chat for the background-run check"
        failures=$((failures + 1))
    fi

    # ask_user through Open WebUI: needs session_id for builtin tools.
    provider_control POST /__control/reset >/dev/null || true
    body="$(python3 - "$OWUI_TEST_MODEL_ASK_USER" <<'PY'
import json
import sys

print(json.dumps({
    "model": sys.argv[1],
    "messages": [{"role": "user", "content": "Ask me a test question."}],
    "stream": True,
    "session_id": "owui-test-smoke-session",
}))
PY
)"
    curl -sS --max-time 90 -X POST "$OWUI_TEST_URL/api/chat/completions" \
        -H "Authorization: Bearer $OWUI_TEST_API_KEY" -H 'Content-Type: application/json' \
        -d "$body" -o "$state_dir/smoke-ask-user.txt" || true
    if grep -q 'ask_user' "$state_dir/smoke-ask-user.txt" 2>/dev/null; then
        log "PASS  Open WebUI returns the ask_user tool call to the client"
    else
        log "FAIL  Open WebUI did not return the ask_user tool call (see $state_dir/smoke-ask-user.txt)"
        failures=$((failures + 1))
    fi

    local attempts=0 offered=""
    while [ "$attempts" -lt 20 ]; do
        offered="$(provider_control GET /__control/requests 2>/dev/null | python3 -c '
import json
import sys

data = json.load(sys.stdin)
for entry in data.get("requests", []):
    body = entry.get("body") or {}
    tools = body.get("tools") or []
    names = [ (tool.get("function") or {}).get("name") for tool in tools if isinstance(tool, dict) ]
    if "ask_user" in names:
        print("yes")
        break
' 2>/dev/null || true)"
        [ "$offered" = "yes" ] && break
        attempts=$((attempts + 1))
        sleep 1
    done
    if [ "$offered" = "yes" ]; then
        log "PASS  Open WebUI offers the ask_user builtin tool to the provider"
    else
        log "FAIL  Open WebUI did not offer ask_user to the provider"
        failures=$((failures + 1))
    fi

    if [ "$failures" -ne 0 ]; then
        log "smoke failed: $failures check(s)"
        return 1
    fi
    log "smoke passed"
}

usage() {
    sed -n '2,30p' "${BASH_SOURCE[0]}" | sed -n 's/^# \{0,1\}//p'
}

main() {
    local command="${1:-}"
    case "$command" in
        start)
            shift
            start
            if [ "${1:-}" = "--smoke" ]; then
                local smoke_instance
                smoke_instance="$(instance_id)"
                smoke
                stop
                if podman pod exists "$(pod_name "$smoke_instance")" \
                    || podman volume exists "$(volume_name "$smoke_instance")"; then
                    die "teardown left harness resources behind for $smoke_instance"
                fi
                log "teardown clean: no harness pod or volume left"
            fi
            ;;
        stop) stop ;;
        status) status ;;
        smoke) smoke ;;
        env) printf '%s\n' "$env_file" ;;
        restart)
            stop
            start
            ;;
        -h | --help | help | "") usage ;;
        *) die "unknown command: $command (try --help)" ;;
    esac
}

main "$@"
