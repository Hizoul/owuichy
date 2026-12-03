#!/usr/bin/env bash
# Build the owuichy Arch package on this host (no container) and install it.
# Usage: scripts/install-local.sh           # fast: skips the package checks
#        CHECK=1 scripts/install-local.sh   # also run the package's check() suite
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
pkgver=0.1.0
# Reuse one Cargo target dir across runs so rebuilds stay incremental.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_root/target}"

work="$(mktemp -d "${TMPDIR:-/tmp}/owuichy-local.XXXXXX")"
trap 'rm -rf "$work"' EXIT

# Same source allowlist as scripts/build-arch-package.sh.
archive="$work/owuichy-$pkgver.tar.gz"
tar --exclude='.env' --exclude='.env.*' --exclude='target' --exclude='.git' \
    --exclude='*.sqlite*' --exclude='*.db' \
    --transform="s,^,owuichy-$pkgver/," -czf "$archive" \
    Cargo.toml Cargo.lock LICENSE .gitattributes about.toml deny.toml licenses app crates spike \
    scripts packaging integrations docs/install-arch.md docs/dependency-policy.md
source_sha="$(sha256sum "$archive")"
source_sha="${source_sha%% *}"
recipe="$(< packaging/arch/PKGBUILD.in)"
printf '%s\n' "${recipe//@SOURCE_SHA256@/$source_sha}" > "$work/PKGBUILD"
bash -n "$work/PKGBUILD"
desktop-file-validate packaging/owuichy.desktop

# The old omarchy-owui package ships the same D-Bus service file; remove it first.
if pacman -Q omarchy-owui >/dev/null 2>&1; then
    sudo pacman -R --noconfirm omarchy-owui
fi

check_flag="--nocheck"
[[ "${CHECK:-0}" == 1 ]] && check_flag=""
cd "$work"
makepkg -si --noconfirm --cleanbuild $check_flag
