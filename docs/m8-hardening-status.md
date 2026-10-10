# M8 hardening continuation checkpoint

**Updated:** 2026-10-10 10:25 CEST
**Purpose:** Durable handoff for the active M8 work; update this file in place as gates close. This is not a release-complete claim.

## Workspace state

- Repository: `/home/mmb/git/omarchy-owui`
- Branch: `main`; committed HEAD: `7f4dbe0` (verified local Arch package checkpoint)
- M7 robustness, M8 benchmark/security/streaming, and related docs/tests form this checkpoint. The user authorized committing this checkpoint without pushing on 2026-10-09; that approval does not authorize subsequent commits or a push.
- The dependency-policy/MIT manifest slice is locally verified and ready for its authorized checkpoint. No repository was created, no push occurred, and no host package/desktop configuration was changed.
- The user authorized autonomous continuation and verified local checkpoint commits on 2026-10-10. Repository creation, all pushes/publication, and hosted CI are deferred until the user is confident the application is ready to release; do not treat an implementation checkpoint as permission to publish.

## Verified since the previous checkpoint

- Cargo-deny 0.20.2 passes advisories/bans/licenses/sources for the locked Linux workspace graph; eight duplicate-family warnings remain visible. No advisory IDs are ignored. A negative source policy exits 8 with `source-not-allowed`. All eight own workspace crates inherit MIT and set `publish = false` without skipping license checks; Rust 1.85 metadata and the complete host verification script pass (68 QML cases). See `docs/dependency-policy.md`.
- Cargo-about 0.9.2's initial inventory succeeds but is not a complete-notices gate: 229 app-graph crate versions and 120 license-text records include synthesized generic records. Pinned upstream attribution research is running for CXX-Qt, async-stream, linux-keyutils and Apache-default records. Its result must be verified before bundling or claiming complete notices.

- Independent read-only review of `6488ee4` found no concrete security/correctness blockers and reran the focused host transcript fixture successfully.
- Arch packaging: `scripts/build-arch-package.sh /home/mmb/.hermes/cache/scratch/owui-arch-package` exited 0 with release compilation, workspace tests and 68 passing QML tests. Source archive inspection found no excluded .env/Git/target/database paths. `scripts/verify-arch-package.sh` exited 0 after correcting the hicolor dependency; it asserts installed standalone startup, persisted release settings, private-bus cold activation, upgrade from pkgrel 1 to 2 and uninstall while preserving synthetic SQLite/config/data. No package was installed on the host. The artifact directory contains the tested local packages; it is not committed or published.
- Namcap final report has no E findings. Warnings remain for the optional plugin's Quickshell/Omarchy imports, loader/GCC implicit library handling and runtime-loaded Wayland dependency. Historical schema migrations, real Wayland/bar/plugin visuals, packaged performance and complete third-party distribution notices remain open. `docs/install-arch.md` records the layout and honest install/upgrade/recovery boundaries. User chose MIT for project-owned code.
- Independent package review found no blockers and passed shell/desktop-file validation. Nonblocking release follow-up: ship a package-specific plugin guide instead of the development README, alongside the complete third-party notices; the repository install guide already has the correct packaged procedure.

- Containerized CI (2026-10-10): `ci/Containerfile` uses a digest-pinned Rust 1.98.1 / Debian trixie base with Qt 6.8.2. The GitHub Actions workflow builds and runs this same Podman image with an isolated D-Bus session. `actionlint` 1.7.7 passed, as did image build and full in-container `scripts/verify-workspace.sh` (exit 0), including all 68 QML tests and native smoke. Image inspection checks confirmed no `.env`, `.git`, or host target directory was copied. Hosted GitHub Actions remains unverified.
- The container exposed a genuine tail-follow edge case: after long content shrinks to fit, Qt 6.8 can emit no scroll event and leave following disabled. A focused new regression failed before the correction; the production content-height handler now restores following when all content fits. Full container and host verification scripts both passed afterward (68 QML tests each). The host verification was rerun after the unrelated system crash interrupted its earlier run.
- Nonfatal container smoke warnings remain: Fusion Dialog implicit-width binding loops, teardown `activeFocusItem` null access, and an undefined-to-QString assignment. They did not fail the smoke; they are not evidence of warning-free UI or live compositor acceptance. See `docs/container-ci.md` for commands and boundaries.

- Before the authorized checkpoint commit, `bash scripts/verify-workspace.sh` was rerun successfully (exit 0): workspace formatting, tests, Clippy, release build and native smoke. CI/package work remained paused; nothing was pushed.

- `bash scripts/verify-workspace.sh` passed on the host's stable Rust toolchain: formatting, workspace tests, Clippy, release build, native smoke, and 67 QML tests.
- Installed Rust 1.85.0 and ran `RUSTUP_TOOLCHAIN=1.85.0 bash scripts/verify-workspace.sh`; it exited 0. The same full gates, including 67 QML tests and native smoke, passed at the declared MSRV. Qt/GCC C++ header warnings appeared but did not fail the gates.
- Explicit keyring-backed mock test `mapped_sync_retries_after_outage_and_resumes_when_remote_returns` passed: a mapped item stays Pending after connection refusal, retries after its deadline, then completes with mock readback. This directly exercises the app-core queue processor, not the Qt worker's timer/restart or a live outage.
- `unavailable_secret_service_leaves_no_provider_credential_artifact` passed. Its child process has no usable D-Bus and the isolated probe SQLite database/WAL files contain neither the synthetic sentinel nor a provider row. This proves the checked disk artifacts only; it does not inspect process memory or logs.
- Independent review of the current uncommitted tree passed with no concrete logic/security blockers. Nonblocking suggestion to clarify the artifact-test boundary has been reflected in the roadmap; the review also notes the retry test's real-time wait and `QMAKE` environment requirement.

## User decisions and repository setup

- CI provider selected: **GitHub Actions**.
- The supplied package-source URL is exactly `https://github.com/hizoul/owui-desktop`.
- The user confirmed on 2026-10-09 that this is the intended repository in their account, but it has not been created yet. Prepare CI and packaging locally first; repository creation and hosted verification come afterward. Do not repeat the failed repository lookups or guess a replacement name. A distributable source-fetching package remains unverified until the repository exists with the required revision.
- The checkout has no configured Git remote. A GitHub Actions workflow can be authored locally, but a hosted run cannot be verified until the workflow is pushed to the correct repository.

## Next steps (do not repeat completed verification)

1. Checkpoint the verified dependency-policy slice, then continue bounded local release gates. Do not repeat completed CI/package builds without a relevant change. Repository creation, pushes and hosted CI stay deferred to final user-approved publication.
2. Resolve the cargo-about attribution gaps against exact upstream source, bundle checked notices and ship a package-specific plugin guide; verify the resulting installed package. Keep public source fetching pending publication approval.
3. Keep M7 live bar click, anchor placement, Pop out, and small-monitor visual acceptance pending for the user. Headless tests do not close this gate.

## M8 gates still open

- Public package source fetching, historical-schema migration, optional live-plugin/compositor verification and complete third-party notices; local install/revision-upgrade/uninstall tests now pass.
- Hosted GitHub Actions run.
- Complete third-party distribution notices and dynamic/native runtime license/source obligations; the Cargo Linux license/ban/source/advisory policy now passes with documented duplicate warnings.
- Actual Qt background-worker reconnect timer/restart and live remote-outage testing.
- Cold packaged startup/rendered UI performance, broader migrations/recovery/platform matrix, and explicit Wayland/HiDPI/theme acceptance.
