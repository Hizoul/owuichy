#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
# Requires the current session's unlocked Secret Service. The probe stores and
# deletes one synthetic credential; it does not use .env or a live Open WebUI account.
# It also drives and kills a real Qt-owned OpenWebUI stream against the loopback mock.
# It verifies remote-create quarantine after the mock accepts a create but loses its response.
qmake_path="${QMAKE:-/usr/bin/qmake6}"
QMAKE="$qmake_path" cargo build -p omarchy-owui
cargo run -p omarchy-owui-app-core --example native_sync_worker_recovery -- \
    "$repo_root/target/debug/omarchy-owui"
