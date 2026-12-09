#!/usr/bin/env bash
# Build the current working tree and run it straight from target/ (no package install).
# Usage: scripts/run-local.sh              # debug build
#        RELEASE=1 scripts/run-local.sh    # optimized build
# Extra arguments are passed to the app.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_root/target}"
export QMAKE="${QMAKE:-/usr/bin/qmake6}"

profile=debug
flags=()
if [[ "${RELEASE:-0}" == 1 ]]; then
    profile=release
    flags=(--release)
fi
cargo build "${flags[@]}" -p owuichy
exec "$CARGO_TARGET_DIR/$profile/owuichy" "$@"
