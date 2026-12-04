#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
# Full-Qt send/rename/search flow against a loopback Open WebUI mock. Needs the
# session's unlocked Secret Service (one synthetic credential, deleted after).
qmake_path="${QMAKE:-/usr/bin/qmake6}"
export TMPDIR="${TMPDIR:-/tmp}"
QMAKE="$qmake_path" cargo build -p owuichy
cargo run -p owuichy-app-core --example native_openwebui_smoke -- \
    "${CARGO_TARGET_DIR:-$repo_root/target}/debug/owuichy"
