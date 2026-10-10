#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${1:-$repo_root}"
provenance=licenses/third-party/provenance.json
jq -e '(.bundle.source_files | type == "array" and length > 0) and
       (.supplement_files | type == "array" and length > 0) and
       (.pins | type == "array" and length > 0) and
       (.unresolved | type == "array" and length > 0)' "$provenance" > /dev/null
check_hash() {
    local file="$1" expected="$2" actual
    [[ "$file" != /* && "$file" != *..* && "$expected" =~ ^[0-9a-f]{64}$ ]]
    actual="$(sha256sum "$file")"
    [[ "${actual%% *}" == "$expected" ]] || {
        printf 'Stale or changed notice input: %s\n' "$file" >&2; return 1;
    }
}
notice_hash="$(jq -er '.bundle.notice_sha256' "$provenance")"
inventory_hash="$(jq -er '.bundle.inventory_sha256' "$provenance")"
check_hash licenses/THIRD_PARTY_NOTICES.txt "$notice_hash"
check_hash licenses/third-party/crates.json "$inventory_hash"
source_rows="$(jq -r '.bundle.source_files[] | [.file, .sha256] | @tsv' "$provenance")"
while IFS=$'\t' read -r file hash; do
    check_hash "$file" "$hash"
done <<< "$source_rows"
supplement_rows="$(jq -r '.supplement_files[] | [.file, .sha256] | @tsv' "$provenance")"
while IFS=$'\t' read -r file hash; do
    check_hash "licenses/third-party/$file" "$hash"
done <<< "$supplement_rows"
jq -e --slurpfile provenance "$provenance" '
    . as $crates | all($provenance[0].pins[]; . as $pin |
        any($crates[]; .name == $pin.name and .version == $pin.version))
' licenses/third-party/crates.json > /dev/null
notice="$(< licenses/THIRD_PARTY_NOTICES.txt)"
[[ "$notice" == *"Carl Lerche"* && "$notice" == *"David Tolnay"* ]]
[[ "$notice" == *"linux-keyutils 0.2.5 remains"* ]]
printf 'Bundled notice bytes, inputs, pinned coverage and supplements verified offline; linux-keyutils attribution remains unresolved\n'
