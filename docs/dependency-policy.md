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
Git repository release. Project crates inherit the user-selected MIT license.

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

## Third-party notices: attribution gate still in progress

`about.toml` uses the same accepted SPDX license set. cargo-about **0.9.2** has
been exercised with the locked app manifest and Linux target. Its first JSON
inventory covers 229 crate versions and 120 distinct license-text records.
That is an inventory result, not yet complete distribution notices: some crates
lack packaged original license texts and the tool synthesizes generic MIT or
Apache text. In particular, the CXX-Qt family, async-stream and linux-keyutils
need original pinned-source attribution review before bundling; project-owned
MIT text must come from this repository's LICENSE rather than a generic
placeholder. The Apache-default records also need an upstream NOTICE check.
Do not claim complete notices merely because cargo-about exits successfully.

The final native package must ship verified dependency notices and a
package-specific optional-plugin guide. Until these are completed, the local
package remains pre-release and must not be published. Dynamic Qt/system
libraries are supplied by their own distribution packages; this document does
not replace their license/source obligations or claim legal certification.
