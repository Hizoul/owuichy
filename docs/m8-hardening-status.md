# M8 hardening continuation checkpoint

**Updated:** 2026-10-09
**Purpose:** Durable handoff for the active M8 work; update this file in place as gates close. This is not a release-complete claim.

## Workspace state

- Repository: `/home/mmb/git/omarchy-owui`
- Branch: `main`; committed HEAD: `d05513e`
- M7 robustness, M8 benchmark/security/streaming, and related docs/tests form this checkpoint. The user authorized committing this checkpoint without pushing on 2026-10-09; that approval does not authorize subsequent commits or a push.
- `git diff --check` passed at this checkpoint. No CI workflow or Arch package source has been added yet.

## Verified since the previous checkpoint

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

1. Add `.github/workflows/ci.yml` for pushes, pull requests, and manual dispatch. Call the existing `scripts/verify-workspace.sh`; install the Qt 6/QML test/runtime and SQLite dependencies; set `QMAKE=/usr/bin/qmake6`; provide a D-Bus session for native smoke. Use least-privilege `contents: read` permissions and pin third-party actions to immutable commit SHAs. Validate locally with `actionlint` or an equivalent parser; hosted CI remains unverified until the intended repository is created and the workflow is pushed with user approval.
2. Prepare and locally verify the Omarchy/Arch package, desktop entry/icon, D-Bus activation, runtime dependencies, and optional plugin install layout using the confirmed intended source URL. Then write install/upgrade/recovery docs against that layout; keep remote source fetching explicitly pending repository creation.
3. Keep M7 live bar click, anchor placement, Pop out, and small-monitor visual acceptance pending for the user. Headless tests do not close this gate.

## M8 gates still open

- Package source/install/upgrade and uninstall verification.
- Hosted GitHub Actions run.
- `cargo-deny` license/ban/source policy (no project policy file/tool run yet).
- Actual Qt background-worker reconnect timer/restart and live remote-outage testing.
- Cold packaged startup/rendered UI performance, broader migrations/recovery/platform matrix, and explicit Wayland/HiDPI/theme acceptance.
