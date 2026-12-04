#!/usr/bin/env bash
set -euo pipefail

# Offscreen fixtures must not initialize the host GTK display/theme plugin.
export QT_QPA_PLATFORMTHEME= QT_STYLE_OVERRIDE=Fusion

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
qmake_path="${QMAKE:-/usr/bin/qmake6}"
qt_bin_dir="$("$qmake_path" -query QT_INSTALL_BINS)"
qmltestrunner="$qt_bin_dir/qmltestrunner"
if [[ ! -x "$qmltestrunner" ]]; then
    printf 'Qt Quick Test runner not found: %s\n' "$qmltestrunner" >&2
    exit 1
fi
QT_QPA_PLATFORM=offscreen "$qmltestrunner" \
    -input "$repo_root/app/tests/qml" -v1
test_data="$(mktemp -d)"
trap 'rm -rf "$test_data"' EXIT
export XDG_CONFIG_HOME="$test_data/config"
QMAKE="$qmake_path" cargo build --manifest-path "$repo_root/Cargo.toml" -p owuichy
binary="${CARGO_TARGET_DIR:-$repo_root/target}/debug/owuichy"

presentation_output="$(XDG_DATA_HOME="$test_data" OWUICHY_PRESENTATION=omarchy \
    OWUICHY_SMOKE_TEST=1 QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    timeout 10s "$binary" --smoke-presentation 2>&1)"
if [[ "$presentation_output" != *PRESENT_AGAIN_READY* ]]; then
    printf 'native QML did not raise an already-visible window on Present\n' >&2
    exit 1
fi
if [[ -r "${XDG_STATE_HOME:-$HOME/.local/state}/omarchy/current/theme/colors.toml" \
        && "$presentation_output" != *OMARCHY_THEME_READY* ]]; then
    printf 'native QML did not load the active Omarchy color palette\n' >&2
    exit 1
fi

set +e
settings_write_output="$(XDG_DATA_HOME="$test_data" OWUICHY_PRESENTATION=omarchy \
    OWUICHY_SMOKE_TEST=1 \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software timeout 5s \
    "$binary" --smoke-presentation --smoke-settings-write 2>&1)"
settings_write_status=$?
set -e
if [[ "$settings_write_status" -ne 0 || "$settings_write_output" != *SETTINGS_WRITE_READY* ]]; then
    printf 'gear settings smoke failed (status=%s): %s\n' \
        "$settings_write_status" "$settings_write_output" >&2
    exit 1
fi

set +e
settings_read_output="$(XDG_DATA_HOME="$test_data" OWUICHY_PRESENTATION=omarchy \
    OWUICHY_SMOKE_TEST=1 \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software timeout 5s \
    "$binary" --smoke-presentation --smoke-settings-read 2>&1)"
settings_read_status=$?
set -e
if [[ "$settings_read_status" -ne 0 || "$settings_read_output" != *SETTINGS_PERSISTED_READY* ]]; then
    printf 'bar presentation preference did not persist across app launches\n' >&2
    exit 1
fi
if [[ "$settings_read_output" != *UI_DENSITY_PERSISTED* ]]; then
    printf 'UI density preference did not persist across app launches\n' >&2
    exit 1
fi
if [[ "$settings_read_output" != *REASONING_DEFAULT_EXPANSION_PERSISTED* ]]; then
    printf 'reasoning expansion preference did not persist across app launches\n' >&2
    exit 1
fi

set +e
title_color_output="$(XDG_DATA_HOME="$test_data" OWUICHY_PRESENTATION=omarchy \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software timeout 5s \
    "$binary" --smoke-title-wrap 2>&1)"
title_color_status=$?
set -e
if [[ "$title_color_status" -ne 0 ]]; then
    printf 'older conversation title color smoke failed (status=%s): %s\n' \
        "$title_color_status" "$title_color_output" >&2
    exit 1
fi

for defaults_mode in configured unconfigured; do
    set +e
    defaults_output="$(XDG_DATA_HOME="$test_data" OWUICHY_PRESENTATION=omarchy \
        QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software timeout 5s \
        "$binary" "--smoke-defaults-$defaults_mode" 2>&1)"
    defaults_status=$?
    set -e
    if [[ "$defaults_status" -ne 0 ]]; then
        printf 'new-chat %s defaults smoke failed (status=%s): %s\n' \
            "$defaults_mode" "$defaults_status" "$defaults_output" >&2
        exit 1
    fi
done

# A message sent from the empty startup draft must create the conversation:
# no "New conversation" row is written on launch, and the first send makes one.
# Its own data dir: it saves a provider profile, and the scenario below counts
# the profiles written to the shared one.
draft_data="$(mktemp -d)"
trap 'rm -rf "$test_data" "$draft_data"' EXIT
draft_output="$(XDG_DATA_HOME="$draft_data" OWUICHY_SMOKE_TEST=1 QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    timeout 15s "$binary" --smoke-draft-send 2>&1)"
printf '%s\n' "$draft_output"
if [[ "$draft_output" != *DRAFT_SEND_READY* ]]; then
    printf 'sending from the empty startup draft did not create a conversation\n' >&2
    exit 1
fi

smoke_output="$(XDG_DATA_HOME="$test_data" OWUICHY_SMOKE_TEST=1 QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    timeout 10s "$binary" --smoke-test 2>&1)"
printf '%s\n' "$smoke_output"
if [[ "$smoke_output" != *LOCAL_HISTORY_READY* ]]; then
    printf 'smoke app did not report its persisted conversation\n' >&2
    exit 1
fi
if [[ "$smoke_output" != *PROFILE_CONFIG_READY* ]]; then
    printf 'smoke app did not report its persisted provider profile\n' >&2
    exit 1
fi
if [[ "$smoke_output" != *DIRECT_STREAM_READY* ]]; then
    printf 'smoke app did not complete a streamed assistant turn\n' >&2
    exit 1
fi
if [[ "$smoke_output" != *LOCAL_SEARCH_READY* ]]; then
    printf 'smoke app did not find the streamed response in local history\n' >&2
    exit 1
fi
database="$test_data/owuichy/client.sqlite3"
if [[ ! -s "$database" ]]; then
    printf 'smoke app did not create its local database\n' >&2
    exit 1
fi
conversation_count="$(sqlite3 "$database" "SELECT COUNT(*) FROM conversations WHERE title = 'Smoke renamed';")"
if [[ "$conversation_count" != "1" ]]; then
    printf 'smoke app did not persist the renamed conversation (count=%s)\n' "$conversation_count" >&2
    exit 1
fi
profile_count="$(sqlite3 "$database" "SELECT COUNT(*) FROM provider_profiles;")"
if [[ "$profile_count" != "1" ]]; then
    printf 'smoke app did not persist the expected provider profile (count=%s)\n' "$profile_count" >&2
    exit 1
fi
assistant_count="$(sqlite3 "$database" "SELECT COUNT(*) FROM messages WHERE role_json = '\"assistant\"' AND content_blocks_json LIKE '%Smoke response%';")"
if [[ "$assistant_count" != "1" ]]; then
    printf 'smoke app did not persist the streamed assistant response (count=%s)\n' "$assistant_count" >&2
    exit 1
fi
completed_generation_count="$(sqlite3 "$database" "SELECT COUNT(*) FROM messages WHERE role_json = '\"assistant\"' AND json_extract(metadata_json, '$.\"generation.state\"') = 'completed' AND json_extract(metadata_json, '$.\"generation.route\"') = 'direct';")"
if [[ "$completed_generation_count" != "1" ]]; then
    printf 'smoke app did not persist a completed Direct generation state (count=%s)\n' "$completed_generation_count" >&2
    exit 1
fi

set +e
XDG_DATA_HOME="$test_data" QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    timeout 2s "$binary" >/dev/null 2>&1
normal_exit=$?
set -e
if [[ "$normal_exit" -ne 124 ]]; then
    printf 'normal app exited unexpectedly (status %s)\n' "$normal_exit" >&2
    exit 1
fi

printf 'native QML local-history smoke passed\n'
bash "$repo_root/scripts/test-native-generation-recovery.sh" "$binary"
