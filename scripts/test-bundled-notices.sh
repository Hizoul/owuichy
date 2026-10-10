#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
fixture="$(mktemp -d)"
trap 'rm -rf "$fixture"' EXIT
cp -r licenses "$fixture/"
source_files="$(jq -er '.bundle.source_files[].file' licenses/third-party/provenance.json)"
while IFS= read -r file; do
    cp --parents -- "$file" "$fixture/"
done <<< "$source_files"
bash scripts/verify-bundled-notices.sh "$fixture"
printf '\nchanged dependency input\n' >> "$fixture/Cargo.lock"
if bash scripts/verify-bundled-notices.sh "$fixture" > "$fixture/rejected.log" 2>&1; then
    printf 'Changed Cargo.lock unexpectedly accepted\n' >&2; exit 1
fi
[[ "$(< "$fixture/rejected.log")" == *'Stale or changed notice input: Cargo.lock'* ]]
cp Cargo.lock "$fixture/Cargo.lock"
printf '\nchanged original attribution\n' >> "$fixture/licenses/third-party/async-stream-0.3.6-LICENSE"
if bash scripts/verify-bundled-notices.sh "$fixture" > "$fixture/rejected.log" 2>&1; then
    printf 'Changed original attribution unexpectedly accepted\n' >&2; exit 1
fi
[[ "$(< "$fixture/rejected.log")" == *'Stale or changed notice input: licenses/third-party/async-stream-0.3.6-LICENSE'* ]]
cp licenses/third-party/async-stream-0.3.6-LICENSE "$fixture/licenses/third-party/async-stream-0.3.6-LICENSE"
jq 'del(.supplement_files)' "$fixture/licenses/third-party/provenance.json" > "$fixture/malformed.json"
mv "$fixture/malformed.json" "$fixture/licenses/third-party/provenance.json"
if bash scripts/verify-bundled-notices.sh "$fixture" > "$fixture/rejected.log" 2>&1; then
    printf 'Missing supplement provenance unexpectedly accepted\n' >&2; exit 1
fi
cp licenses/third-party/provenance.json "$fixture/licenses/third-party/provenance.json"
# Force the enumeration producer to fail, independently of JSON validation.
jq() {
    if [[ "$*" == *"$JQ_FAILURE_QUERY"* ]]; then
        command jq "$@"
        return 42
    fi
    command jq "$@"
}
export -f jq
for query in '.bundle.source_files[]' '.bundle.notice_sha256' '.bundle.inventory_sha256'; do
    export JQ_FAILURE_QUERY="$query"
    if bash scripts/verify-bundled-notices.sh "$fixture" > "$fixture/rejected.log" 2>&1; then
        printf 'Failed jq producer unexpectedly accepted: %s\n' "$query" >&2; exit 1
    fi
done
unset -f jq
unset JQ_FAILURE_QUERY
printf 'Notice input/attribution mutation rejection tests passed\n'
