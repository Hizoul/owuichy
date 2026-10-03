# ADR-0003: Use CXX-Qt for the native Rust/QML shell

- **Status:** Accepted for Milestone 1 (verified 2026-10-03)
- **Date:** 2026-10-03

## Context

Milestone 1 requires a runnable Rust application with Qt Quick/QML, and the product must not use a browser-based UI. The host has Qt 6.11.2 Core, QML, Quick, Quick Controls, DBus, `qmake6`, CMake 4.4.3, GCC 16.2.1, and Rust/Cargo 1.98.1 installed. Crates.io metadata reports CXX-Qt 0.10.0 with Rust 1.85 minimum, so the installed Rust toolchain satisfies its declared MSRV. The Qt installation exposes `/usr/bin/qmake6`, not a `qmake` executable; CXX-Qt's Cargo build supports selecting qmake through the `QMAKE` environment variable.[1]

## Decision

Use CXX-Qt 0.10.0's Cargo executable build path for the first native application slice. Keep QML presentation in the app and Rust logic in the app/core crates. Use CXX-Qt `QObject` properties and invokables as the narrow UI bridge.[2] Perform provider work off the UI thread, then queue state updates onto the Qt event loop through `CxxQtThread`.[3][4]

Set `QMAKE=/usr/bin/qmake6` for build/test commands only. Do not add symlinks or modify the host's system configuration.

## Verification (Milestone 1)

The CXX-Qt executable builds against the installed Qt 6.11.2 stack and the offscreen QML smoke passes. `scripts/smoke-native-app.sh` confirms the UI creates a local conversation, persists a provider profile, discovers a model from the mock OpenAI-compatible server, sends a direct turn, streams the response, and stores the assistant row. `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo build --workspace --release` pass. The build emits host warnings from Qt headers under GCC 16 and the configured Gold linker; no Rust lint warnings remain.

The app pins `cxx = 1.0.176` and `cxx-gen = 0.7.176` to keep generated bridge symbols compatible with the verified CXX-Qt 0.10 Cargo example. It sets `QMAKE=/usr/bin/qmake6` for build commands only; no system configuration is changed.

## Consequences

- CXX-Qt and Qt are app-shell dependencies; provider, storage, and secret-service logic remain in ordinary Rust crates.
- Qt/QML errors and state changes must not block the UI thread.
- QMAKE path selection is per process and remains outside committed configuration.
- The product must fail clearly if Linux Secret Service is unavailable; it must never fall back to plaintext credentials.

## Sources


[1] https://kdab.github.io/cxx-qt/book/getting-started/4-cargo-executable.html
[2] https://kdab.github.io/cxx-qt/book/bridge/extern_rustqt.html
[3] https://github.com/KDAB/cxx-qt/blob/main/examples/qml_features/rust/src/threading.rs
[4] https://docs.rs/cxx-qt/0.10.0/struct.CxxQtThread.html
