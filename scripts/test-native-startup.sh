#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
binary="${1:-$repo_root/target/release/omarchy-owui}"
[[ -x "$binary" ]] || { printf 'Build the native release binary before this test\n' >&2; exit 1; }
profile="$(mktemp -d)"
trap 'rm -rf "$profile"' EXIT
export HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/state"
export XDG_RUNTIME_DIR="$profile/runtime"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
export QT_STYLE_OVERRIDE=Fusion
unset QT_QPA_PLATFORMTHEME
export OMARCHY_OWUI_PRESENTATION=native
export DBUS_SESSION_BUS_ADDRESS="unix:path=$profile/runtime/no-bus"
unset HYPRLAND_INSTANCE_SIGNATURE OMARCHY_OWUI_SMOKE_TEST
set +e
timeout 8s "$binary" --smoke-invalid-qml > "$profile/invalid.out" 2> "$profile/invalid.err"
invalid_status=$?
set -e
[[ "$invalid_status" -eq 1 ]] || {
    printf 'Invalid QML root must exit 1 promptly, got %s\n%s\n' \
        "$invalid_status" "$(< "$profile/invalid.err")" >&2; exit 1;
}
[[ "$(< "$profile/invalid.err")" == *'native QML root failed to load'* ]]
[[ ! -e "$XDG_DATA_HOME/omarchy-owui/client.sqlite3" ]]
OMARCHY_OWUI_SMOKE_TEST=1 timeout 8s "$binary" --smoke-presentation \
    > "$profile/valid.out" 2> "$profile/valid.err"
[[ "$(< "$profile/valid.out")" == *PRESENT_AGAIN_READY* ]]
printf 'Native QML startup failure/valid-root subprocess tests passed\n'
