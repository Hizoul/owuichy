#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
tool="${CARGO_ABOUT:-cargo-about}"
tool_version="$("$tool" --version)"
[[ "$tool_version" == 'cargo-about 0.9.2' ]] || {
    printf 'Notice generation requires reviewed cargo-about 0.9.2\n' >&2; exit 1;
}
mode="${1:-generate}"
[[ "$mode" == generate || "$mode" == --check ]] || { printf 'Usage: generate-notices.sh [--check]\n' >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
args=(generate --config about.toml --manifest-path app/Cargo.toml
      --target x86_64-unknown-linux-gnu --locked --fail)
"$tool" "${args[@]}" --format json --output-file "$work/inventory.json"
# Never silently carry name-scoped clarifications across dependency upgrades.
jq -e --slurpfile provenance licenses/third-party/provenance.json '
    [.crates[].package | {name, version}] as $packages |
    all($provenance[0].pins[]; . as $pin |
        any($packages[]; .name == $pin.name and .version == $pin.version)) and
    all(["cxx-qt", "cxx-qt-lib", "cxx-qt-build", "cxx-qt-gen", "cxx-qt-macro",
         "qt-build-utils", "async-stream", "async-stream-impl", "ryu", "sync_wrapper"][];
        . as $name | ([$packages[] | select(.name == $name)] | length) == 1)
' "$work/inventory.json" > /dev/null
# Preserve both original async-stream MIT sections, not just the first match.
jq -e 'any(.licenses[];
    any(.used_by[]; .crate.name == "async-stream") and
    (.text | contains("Carl Lerche")) and (.text | contains("David Tolnay")))
' "$work/inventory.json" > /dev/null
supplement_rows="$(jq -er '.supplement_files[] | [.file, .sha256] | @tsv' licenses/third-party/provenance.json)"
while IFS=$'\t' read -r file expected; do
    [[ "$file" != /* && "$file" != *..* ]]
    actual="$(sha256sum "licenses/third-party/$file")"
    [[ "${actual%% *}" == "$expected" ]]
done <<< "$supplement_rows"
"$tool" "${args[@]}" --output-file "$work/notices.txt" packaging/notices.hbs
printf '\nProject-owned code: original GPL-3.0-only license\n\n%s\n' "$(< LICENSE)" >> "$work/notices.txt"
if [[ "$mode" == --check ]]; then
    cmp "$work/notices.txt" licenses/THIRD_PARTY_NOTICES.txt
else
    install -Dm644 "$work/notices.txt" licenses/THIRD_PARTY_NOTICES.txt
    jq '[.crates[].package | {name, version, declared_license: .license, source}] | sort_by(.name, .version)' \
        "$work/inventory.json" > "$work/crates.json"
    install -Dm644 "$work/crates.json" licenses/third-party/crates.json
    inputs=(LICENSE Cargo.lock Cargo.toml app/Cargo.toml crates/*/Cargo.toml
            spike/Cargo.toml about.toml packaging/notices.hbs)
    for input in "${inputs[@]}"; do
        hash="$(sha256sum "$input")"
        printf '%s\t%s\n' "$input" "${hash%% *}" >> "$work/source-hashes.tsv"
    done
    jq -Rn '[inputs | split("\t") | {file: .[0], sha256: .[1]}]' \
        < "$work/source-hashes.tsv" > "$work/source-hashes.json"
    notice_hash="$(sha256sum licenses/THIRD_PARTY_NOTICES.txt)"
    inventory_hash="$(sha256sum licenses/third-party/crates.json)"
    jq --slurpfile sources "$work/source-hashes.json" \
        --arg notice "${notice_hash%% *}" --arg inventory "${inventory_hash%% *}" \
        '.bundle = {notice_sha256: $notice, inventory_sha256: $inventory, source_files: $sources[0]}' \
        licenses/third-party/provenance.json > "$work/provenance.json"
    install -m644 "$work/provenance.json" licenses/third-party/provenance.json
fi
jq -r '[.licenses[].used_by[].crate | [.name, .version]] | unique | length | "Notice crate-version coverage: \(.) (linux-keyutils attribution remains unresolved)"' "$work/inventory.json"
