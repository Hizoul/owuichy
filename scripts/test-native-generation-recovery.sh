#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
binary="${1:-$repo_root/target/debug/omarchy-owui}"
[[ -x "$binary" ]] || { printf 'Build the debug native smoke artifact first\n' >&2; exit 1; }
profile="$(mktemp -d)"
app_pid=''
cleanup() {
    if [[ -n "$app_pid" ]]; then
        kill "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
    fi
    rm -rf "$profile"
}
trap cleanup EXIT
export HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/state"
export XDG_RUNTIME_DIR="$profile/runtime"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_STYLE_OVERRIDE=Fusion
unset QT_QPA_PLATFORMTHEME HYPRLAND_INSTANCE_SIGNATURE
export OMARCHY_OWUI_PRESENTATION=native OMARCHY_OWUI_SMOKE_TEST=1
export DBUS_SESSION_BUS_ADDRESS="unix:path=$profile/runtime/no-bus"
export OMARCHY_OWUI_SMOKE_COMPLETION_LOG="$profile/completions.log"
export OMARCHY_OWUI_SMOKE_HOLD_STREAM=1
: > "$OMARCHY_OWUI_SMOKE_COMPLETION_LOG"
database="$XDG_DATA_HOME/omarchy-owui/client.sqlite3"
wait_query() {
    local query="$1" expected="$2" observed=''
    for ((attempt=0; attempt<160; attempt++)); do
        if [[ -s "$database" ]]; then
            if observed="$(sqlite3 -cmd '.timeout 1000' "$database" "$query" 2>/dev/null)"; then
                [[ "$observed" == "$expected" ]] && return 0
            fi
        fi
        kill -0 "$app_pid" 2>/dev/null || {
            printf 'Native fixture exited before persisted checkpoint\n' >&2; return 1;
        }
        sleep 0.05
    done
    printf 'Native persisted checkpoint not reached; expected %s, got %s\n' "$expected" "$observed" >&2
    return 1
}
"$binary" --smoke-test > "$profile/first.log" 2>&1 &
app_pid=$!
wait_query "SELECT COUNT(*) FROM messages WHERE role_json='\"assistant\"' AND json_extract(metadata_json, '$.\"generation.state\"')='running' AND content_blocks_json LIKE '%Smoke response%';" 1
assistant_id="$(sqlite3 "$database" "SELECT message_id FROM messages WHERE role_json='\"assistant\"';")"
owner="$(sqlite3 "$database" "SELECT json_extract(metadata_json, '$.\"generation.owner\"') FROM messages WHERE message_id='$assistant_id';")"
[[ "$owner" == *"|$app_pid|"* ]]
route="$(sqlite3 "$database" "SELECT json_extract(metadata_json, '$.\"generation.route\"') FROM messages WHERE message_id='$assistant_id';")"
[[ "$route" == direct ]]
completion_count="$(wc -l < "$OMARCHY_OWUI_SMOKE_COMPLETION_LOG")"
[[ "$completion_count" -eq 1 ]]
local_count="$(sqlite3 "$database" "SELECT COUNT(*) FROM conversations WHERE sync_policy='local_only' AND sync_instance_id IS NULL;")"
message_count="$(sqlite3 "$database" 'SELECT COUNT(*) FROM messages;')"
active_tip="$(sqlite3 "$database" 'SELECT active_message_id FROM conversations;')"
[[ "$local_count" == 1 && "$message_count" == 2 && "$active_tip" == "$assistant_id" ]]
snapshot_query="SELECT id||'|'||title||'|'||COALESCE(active_message_id,'')||'|'||sync_policy FROM conversations ORDER BY id; SELECT conversation_id||'|'||message_id||'|'||COALESCE(parent_message_id,'')||'|'||role_json||'|'||content_blocks_json FROM messages ORDER BY message_id;"
snapshot="$(sqlite3 "$database" "$snapshot_query")"
kill -KILL "$app_pid"
wait "$app_pid" 2>/dev/null || true
app_pid=''
# Ordinary native startup, not the send-once --smoke-test route. All provider
# access still resolves to the newly started local debug smoke provider.
unset OMARCHY_OWUI_SMOKE_HOLD_STREAM
"$binary" > "$profile/restart.log" 2>&1 &
app_pid=$!
wait_query "SELECT COUNT(*) FROM messages WHERE message_id='$assistant_id' AND json_extract(metadata_json, '$.\"generation.state\"')='interrupted' AND json_extract(metadata_json, '$.\"generation.owner\"') IS NULL;" 1
# Observe the completed startup/event-loop window, not only the first DB write.
sleep 0.5
kill -0 "$app_pid"
reopened_snapshot="$(sqlite3 "$database" "$snapshot_query")"
completion_count="$(wc -l < "$OMARCHY_OWUI_SMOKE_COMPLETION_LOG")"
[[ "$reopened_snapshot" == "$snapshot" && "$completion_count" -eq 1 ]]
printf 'Full Qt Direct generation kill/relaunch passed: partial content/tree/tip preserved, dead owner interrupted/cleared, no completion replay\n'
