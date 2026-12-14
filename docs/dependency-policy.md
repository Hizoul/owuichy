# Dependency and distribution policy

## Automated dependency gate

```sh
CARGO_DENY=/path/to/cargo-deny bash scripts/check-dependencies.sh
```

The script requires **cargo-deny 0.20.2** and checks the locked workspace graph
for the initial **x86_64 Linux GNU** release. The tested tool was downloaded
from EmbarkStudios' official release and verified against its published SHA-256.
The tool is a development dependency, not shipped application runtime.

`deny.toml` rejects unknown registry/Git sources, undeclared or unapproved
licenses, external wildcard version requirements and advisory violations.
No advisory IDs or license violations are ignored. Local workspace path
requirements are allowed because they belong to the exact source snapshot;
all workspace crates have `publish = false` and still undergo license checks.
This blocks accidental crates.io publication, not a later explicitly approved
Git repository release. Project crates inherit the user-selected GPL-3.0-only license.

Duplicate transitive crate versions produce warnings. The current lockfile
contains parallel versions required by existing upstream dependency families;
these are reported, not hidden by skip lists. A passing check with those
warnings is not proof of a warning-free dependency graph. Windows/other-target
compatibility and system Qt/runtime dependency licensing are separate from
this Linux Cargo graph check. Advisory data changes over time; rerun the gate
before a release rather than treating today's result as permanent security
approval. This gate is separate from the credential/live-service tests and
from CI publication, which remains deferred.

## Verified local evidence (2026-10-10)

- The gate exits 0: advisories, bans, licenses and sources all report `ok`.
- Eight duplicate-family warnings remain: base64, codespan-reporting, foldhash,
  getrandom, hashbrown, syn, thiserror and thiserror-impl.
- A negative scratch policy denying all registries exits 8 with
  `source-not-allowed`, confirming source rejection is exercised rather than
  merely described. Initial undeclared workspace licenses also failed until
  the actual MIT metadata was added; no private-license skip was enabled.
- The complete host verification script passes after the manifest/config edits,
  including all 68 QML cases. Rust 1.85 metadata validates all eight workspace
  crates as MIT with crates.io publication disabled. No lockfile or dependency
  version was changed by this slice.

## Third-party notices: verified bundle, one upstream evidence gap

`about.toml` uses the same accepted SPDX license set. cargo-about **0.9.2**
generates a locked app/Linux inventory covering 229 crate versions. Hash-pinned
clarifications preserve both original async-stream MIT sections and pinned
CXX-Qt license texts; the latter's upstream MIT text itself has placeholders,
so the bundle also retains the exact SPDX appendix from 655 archived files.
The original archives were verified against Cargo.lock before taking these
attributions. Codespan-reporting has two locked versions: the older original
license is a supplement, not a name-wide override that would mislabel the newer
version. Ryu/sync_wrapper original source headers and the original project MIT
text are preserved. The checked exact upstream inventories had no NOTICE-named
files for the three Apache-selected cases; this is bounded evidence, not a
legal conclusion.

**Still unresolved:** linux-keyutils 0.2.5 lacks the README-linked original
license files in both its archive and exact upstream revision. The published
README and version/revision evidence are shipped, and its generic selected MIT
text is explicitly labeled synthesized. No owner/year was invented. This is
still a publication/complete-attribution blocker; generator success does not
close it. See `licenses/third-party/README.md` and `provenance.json`.

```sh
CARGO_ABOUT=/path/to/cargo-about bash scripts/generate-notices.sh
CARGO_ABOUT=/path/to/cargo-about bash scripts/generate-notices.sh --check
bash scripts/verify-bundled-notices.sh
bash scripts/test-bundled-notices.sh
```

Generation requires reviewed cargo-about 0.9.2 and jq and may fetch exact pinned
upstream files. It refuses unsupported version drift in clarified crates.
`--check` regenerates and compares exact notice bytes. Offline verification uses
the checked provenance hashes for Cargo.lock, manifests, template, generated
inventory, notice text and original supplements; it does not claim to rediscover
upstream licensing offline. Negative fixture tests reject changed lockfile and
original-attribution bytes. The package build executes those offline gates, and
its installed-file probe asserts both MIT sections and the unresolved-gap label.

The native package ships this bundle and a package-specific optional-plugin
guide. The unresolved upstream item keeps it pre-release. Dynamic Qt/system
libraries are supplied by their own distribution packages; this document does
not replace their license/source obligations or claim legal certification.
