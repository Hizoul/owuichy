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
bash scripts/test-native-schema-upgrade.sh "$repo_root/target/release/omarchy-owui" "$repo_root/crates/storage/tests/fixtures/m1-e425223.sql"
bash scripts/smoke-native-app.sh
