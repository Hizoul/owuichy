# Containerized native verification

The GitHub Actions workflow and local checks use the same Podman image and the
existing `scripts/verify-workspace.sh`. The Ubuntu runner only hosts Podman;
Qt, Rust and the application build run inside Debian trixie.

## Local use

From the repository root:

```sh
podman build --tag localhost/omarchy-owui-ci --file ci/Containerfile .
podman run --rm localhost/omarchy-owui-ci
```

The image pins the Rust 1.98.1 base by digest and declares Qt 6 development,
QML/QtTest runtime, SQLite, OpenSSL and D-Bus dependencies. Debian packages are
resolved when built, so the image is not a bit-for-bit reproducible snapshot of
apt repositories. The verification command starts its own D-Bus session and
runs format, workspace tests, Clippy, release build and the offscreen native
smoke. This includes the debug-only native smoke build. No host display,
Secret Service, home directory or source bind mount is passed to the container.
The context allowlist and explicit COPY instructions exclude `.env`, `.git`,
host Cargo configuration and build products. Container builds still require
network access for Debian and Cargo downloads; they are not an offline gate.

## CI scope

`.github/workflows/ci.yml` runs on push, pull request and manual dispatch, with
read-only repository permissions, no persisted checkout credential, an immutable
checkout action SHA, concurrency cancellation and a 45-minute job limit. It
builds the same Containerfile and runs its default verification command.

Ignored Secret-Service/live tests are not enabled: credentials are neither
required nor supplied. Live Open WebUI compatibility, locked keyring behavior,
Wayland/HiDPI visuals and actual bar-click behavior remain separate gates.
The container is not a distributable Arch package, and its smoke is not proof
of packaged startup or compositor acceptance. Rust 1.85 MSRV verification is
recorded separately in the M8 checkpoint, not covered by this single-toolchain
container.

Hosted CI cannot be verified until the intended repository is created and this
workflow is pushed with user approval. Local workflow syntax is checked with
`actionlint` 1.7.7; that does not emulate a GitHub-hosted runner.
