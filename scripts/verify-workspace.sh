#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
export QMAKE="${QMAKE:-/usr/bin/qmake6}"

cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace --release
bash scripts/test-native-startup.sh
bash scripts/smoke-native-app.sh
