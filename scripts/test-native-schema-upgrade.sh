#!/usr/bin/env bash
set -euo pipefail
binary="${1:?native executable required}"
fixture="${2:?historical SQL fixture required}"
[[ -x "$binary" && -s "$fixture" ]]
profile="$(mktemp -d)"
app_pid=''
stop_child() {
    if [[ -n "$app_pid" ]]; then
        kill "$app_pid" 2>/dev/null || true
        for ((attempt=0; attempt<20; attempt++)); do
            kill -0 "$app_pid" 2>/dev/null || break
            sleep 0.05
        done
        if kill -0 "$app_pid" 2>/dev/null; then
            kill -KILL "$app_pid" 2>/dev/null || true
        fi
        wait "$app_pid" 2>/dev/null || true
        app_pid=''
    fi
}
cleanup() {
    stop_child
    rm -rf "$profile"
}
trap cleanup EXIT
trap 'printf "Historical native upgrade failed at line %s\n" "$LINENO" >&2' ERR
export HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/state" XDG_RUNTIME_DIR="$profile/runtime"
mkdir -p "$XDG_DATA_HOME/omarchy-owui" "$XDG_CONFIG_HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_STYLE_OVERRIDE=Fusion
export OMARCHY_OWUI_PRESENTATION=native DBUS_SESSION_BUS_ADDRESS="unix:path=$profile/no-bus"
unset QT_QPA_PLATFORMTHEME HYPRLAND_INSTANCE_SIGNATURE OMARCHY_OWUI_SMOKE_TEST OMARCHY_OWUI_BAR_START
database="$XDG_DATA_HOME/omarchy-owui/client.sqlite3"
if [[ -n "${3:-}" ]]; then
    # Clone the disposable lifecycle probe's pre-upgrade database; never write
    # to or remove a caller-supplied source database.
    [[ -s "$3" ]]
    cp -- "$3" "$database"
else
    sqlite3 "$database" < "$fixture"
fi
printf 'private-config-sentinel\n' > "$XDG_CONFIG_HOME/sentinel"
sentinel="$(sha256sum "$XDG_CONFIG_HOME/sentinel")"
projection="SELECT json_array(id,title,created_at_ms,updated_at_ms,active_message_id,remote_mappings_json) FROM conversations ORDER BY id; SELECT json_array(sequence,conversation_id,message_id,parent_message_id,role_json,timestamp_ms,provider,model,content_blocks_json,metadata_json) FROM messages ORDER BY sequence; SELECT json_array(id,name,base_url,default_model,credential_id,created_at_ms,updated_at_ms) FROM provider_profiles ORDER BY id;"
original="$(sqlite3 "$database" "$projection")"
for pass in first reopen; do
    "$binary" > "$profile/$pass.log" 2>&1 &
    app_pid=$!
    ready=false
    deadline=$((SECONDS + 10))
    while ((SECONDS < deadline)); do
        if version="$(sqlite3 -cmd '.timeout 100' "$database" "SELECT value FROM local_schema_metadata WHERE key='search_index_version';" 2>/dev/null)" && [[ "$version" == 2 ]]; then
            ready=true
            break
        fi
        kill -0 "$app_pid"
        sleep 0.05
    done
    [[ "$ready" == true ]]
    # Bounded observation only: the existing marker on reopen is not a fresh
    # UI-ready acknowledgment. Storage API reopen is verified separately.
    sleep 0.5
    kill -0 "$app_pid"
    stop_child
    current="$(sqlite3 "$database" "$projection")"
    integrity="$(sqlite3 "$database" 'PRAGMA integrity_check;')"
    foreign_keys="$(sqlite3 "$database" 'PRAGMA foreign_key_check;')"
    defaults="$(sqlite3 "$database" "SELECT COUNT(*) FROM conversations WHERE sync_policy='local_only' AND sync_instance_id IS NULL; SELECT COUNT(*) FROM messages WHERE remote_mappings_json='{}';")"
    index_counts="$(sqlite3 "$database" 'SELECT COUNT(*) FROM conversation_title_search; SELECT COUNT(*) FROM message_search;')"
    [[ "$current" == "$original" && "$integrity" == ok && -z "$foreign_keys" ]]
    [[ "$defaults" == $'1\n3' && "$index_counts" == $'1\n3' ]]
    title_hits="$(sqlite3 "$database" "SELECT COUNT(*) FROM conversation_title_search WHERE conversation_title_search MATCH 'Heritage';")"
    body_hits="$(sqlite3 "$database" "SELECT COUNT(*) FROM message_search WHERE message_search MATCH 'Legacy';")"
    reasoning_hits="$(sqlite3 "$database" "SELECT COUNT(*) FROM message_search WHERE message_search MATCH 'Archived';")"
    [[ "$title_hits" == 1 && "$body_hits" == 1 && "$reasoning_hits" == 1 ]]
    preserved_sentinel="$(sha256sum "$XDG_CONFIG_HOME/sentinel")"
    [[ "$preserved_sentinel" == "$sentinel" ]]
done
printf 'NATIVE_HISTORICAL_UPGRADE_PASSED: M1 populated branches/provenance/provider preserved; private defaults, FTS backfill, integrity and ordinary reopen\n'
