# M8 hardening continuation checkpoint

**Updated:** 2026-10-10 10:25 CEST
**Purpose:** Durable handoff for the active M8 work; update this file in place as gates close. This is not a release-complete claim.

## Workspace state

- Repository: `/home/mmb/git/omarchy-owui`
- Branch: `main`; committed HEAD: `16f525b`
- M7 robustness, M8 benchmark/security/streaming, and related docs/tests form this checkpoint. The user authorized committing this checkpoint without pushing on 2026-10-09; that approval does not authorize subsequent commits or a push.
- The Podman/GitHub Actions slice and Qt tail-follow correction are locally verified and approved for commit. No Arch package source has been added. No repository was created, no push occurred, and no desktop configuration was changed.
- The user authorized autonomous continuation and verified local checkpoint commits on 2026-10-10. Repository creation, all pushes/publication, and hosted CI are deferred until the user is confident the application is ready to release; do not treat an implementation checkpoint as permission to publish.

## Verified since the previous checkpoint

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

1. Commit the approved Podman CI/tail-follow slice, then continue the ordered local release gates autonomously in bounded verified slices. Do not repeat Ubuntu/Podman/action research or completed container verification without a relevant change. Repository creation, pushes and hosted CI are explicitly deferred to the final user-approved publication stage.
2. Prepare and locally verify the Omarchy/Arch package, desktop entry/icon, D-Bus activation, runtime dependencies, and optional plugin install layout using the confirmed intended source URL. Then write install/upgrade/recovery docs against that layout; keep remote source fetching explicitly pending repository creation.
3. Keep M7 live bar click, anchor placement, Pop out, and small-monitor visual acceptance pending for the user. Headless tests do not close this gate.

## M8 gates still open

- Package source/install/upgrade and uninstall verification.
- Hosted GitHub Actions run.
- `cargo-deny` license/ban/source policy (no project policy file/tool run yet).
- Actual Qt background-worker reconnect timer/restart and live remote-outage testing.
- Cold packaged startup/rendered UI performance, broader migrations/recovery/platform matrix, and explicit Wayland/HiDPI/theme acceptance.
