#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
output="${1:?Pass the absolute artifact directory from build-arch-package.sh}"
output="$(cd "$output" && pwd)"
cd "$repo_root"
[[ -f "$output/omarchy-owui-0.1.0-1-x86_64.pkg.tar.zst" ]]
podman build --tag localhost/omarchy-owui-arch-build --file packaging/arch/Containerfile .
# Refresh recipe metadata against the existing checked source archive.
source_sha="$(sha256sum "$output/omarchy-owui-0.1.0.tar.gz")"
source_sha="${source_sha%% *}"
recipe="$(< packaging/arch/PKGBUILD.in)"
printf '%s\n' "${recipe//@SOURCE_SHA256@/$source_sha}" > "$output/PKGBUILD"
# Repackage the already-checked release binary as a newer package revision.
# This verifies package lifecycle preservation, not a schema-version migration.
podman run --rm --userns=keep-id --user "$(id -u):$(id -g)" \
    --volume "$output:/home/builder/build:rw" \
    localhost/omarchy-owui-arch-build bash -c '
        set -euo pipefail
        makepkg --repackage --force --noconfirm
        recipe="$(< PKGBUILD)"
        printf "%s\n" "${recipe/pkgrel=1/pkgrel=2}" > PKGBUILD
        makepkg --repackage --force --noconfirm
        recipe_report="$(namcap PKGBUILD)"
        package_report="$(namcap omarchy-owui-0.1.0-2-x86_64.pkg.tar.zst)"
        printf "%s\n%s\n" "$recipe_report" "$package_report"
        [[ "$recipe_report" != *" E: "* && "$package_report" != *" E: "* ]]
        makepkg --printsrcinfo > .SRCINFO
    '
podman build --tag localhost/omarchy-owui-arch-runtime \
    --file packaging/arch/Runtime.Containerfile .
podman run --rm --volume "$output:/artifacts:ro" \
    --volume "$repo_root/scripts/test-arch-package-in-container.sh:/probe.sh:ro" \
    --volume "$repo_root/scripts/test-native-schema-upgrade.sh:/schema-probe.sh:ro" \
    --volume "$repo_root/crates/storage/tests/fixtures/m1-e425223.sql:/historical.sql:ro" \
    localhost/omarchy-owui-arch-runtime bash /probe.sh /artifacts
