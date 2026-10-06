#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
qmake_path="${QMAKE:-/usr/bin/qmake6}"
test_data="$(mktemp -d)"
trap 'rm -rf "$test_data"' EXIT
QMAKE="$qmake_path" cargo build --manifest-path "$repo_root/Cargo.toml" -p omarchy-owui
binary="$repo_root/target/debug/omarchy-owui"

presentation_output="$(XDG_DATA_HOME="$test_data" OMARCHY_OWUI_SMOKE_TEST=1 QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    timeout 10s "$binary" --smoke-presentation 2>&1)"
if [[ "$presentation_output" != *PRESENT_AGAIN_READY* ]]; then
    printf 'native QML did not raise an already-visible window on Present\n' >&2
    exit 1
fi

smoke_output="$(XDG_DATA_HOME="$test_data" OMARCHY_OWUI_SMOKE_TEST=1 QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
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
database="$test_data/omarchy-owui/client.sqlite3"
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
