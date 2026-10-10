#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
tool="${CARGO_DENY:-cargo-deny}"
if [[ "$("$tool" --version)" != 'cargo-deny 0.20.2' ]]; then
    printf 'Dependency gate requires cargo-deny 0.20.2; review tool/policy upgrades explicitly\n' >&2
    exit 1
fi
"$tool" --locked check
