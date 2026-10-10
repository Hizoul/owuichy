#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
output="${1:-$(mktemp -d "${TMPDIR:-/tmp}/owui-arch-package.XXXXXX")}"
mkdir -p "$output"
output="$(cd "$output" && pwd)"
case "$output/" in "$repo_root/"*) printf 'Package output must be outside the repository\n' >&2; exit 1 ;; esac
cd "$repo_root"
archive="$output/omarchy-owui-0.1.0.tar.gz"
# Explicit source allowlist: no .env, personal state, Git metadata or build trees.
tar --exclude='.env' --exclude='.env.*' --exclude='target' --exclude='.git' \
    --exclude='*.sqlite*' --exclude='*.db' \
    --transform='s,^,omarchy-owui-0.1.0/,' -czf "$archive" \
    Cargo.toml Cargo.lock LICENSE .gitattributes about.toml deny.toml licenses app crates spike \
    scripts packaging integrations docs/install-arch.md docs/dependency-policy.md
source_sha="$(sha256sum "$archive")"
source_sha="${source_sha%% *}"
recipe="$(< packaging/arch/PKGBUILD.in)"
printf '%s\n' "${recipe//@SOURCE_SHA256@/$source_sha}" > "$output/PKGBUILD"
bash -n "$output/PKGBUILD"
desktop-file-validate packaging/omarchy-owui.desktop
podman build --tag localhost/omarchy-owui-arch-build --file packaging/arch/Containerfile .
podman run --rm --userns=keep-id --user "$(id -u):$(id -g)" \
    --volume "$output:/home/builder/build:rw" \
    localhost/omarchy-owui-arch-build \
    bash -c 'makepkg --noconfirm --cleanbuild && makepkg --printsrcinfo > .SRCINFO'
printf 'Arch package output: %s\n' "$output"
