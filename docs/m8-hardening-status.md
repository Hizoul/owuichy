# Hardening status

**Updated:** 2026-12-04. Durable handoff for release hardening; update in place as gates close. This is not a release-complete claim. The earlier, much longer checkpoint log (2026-10, including every Direct-era fixture and live-probe record) is in git history at `0b4d43b`.

## Scope change

Owuichy is now a pure Open WebUI client (see `PROJECT_GOAL.md`, `ROADMAP.md`). Removed: the `provider-openai` crate, provider profiles in storage and app-core, the Direct generation route, the route selector/Direct model picker/provider settings, the loopback OpenAI-style smoke server, and the Direct-based native scenarios (`--smoke-test`, `--smoke-draft-send`, `scripts/test-native-generation-recovery.sh`). Evidence in the old log that depended on those is void.

## Verified on 2026-12-04 (host, debug build, local mocks)

- `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo fmt --all` clean; `cargo test --workspace` passes.
- QML suite: 158 cases pass.
- `bash scripts/smoke-native-app.sh` passes (presentation, settings persistence, new-chat defaults, title wrap, normal startup).
- `bash scripts/test-native-sync-worker-recovery.sh` passes with `CARGO_TARGET_DIR` honored and `TMPDIR=/tmp`: outage retry, active-lease recovery, persisted task reconciliation, Qt-owned OpenWebUI generation kill/relaunch without replay, ambiguous-create quarantine.
- New `bash scripts/test-native-openwebui-smoke.sh` passes: the real Qt app against a stateful loopback Open WebUI mock (`crates/app-core/examples/native_openwebui_smoke.rs`, QML hook `--smoke-openwebui-flow`). It proves a draft send creates exactly one Synced remote chat, the streamed answer is imported and stored as a Completed Open WebUI generation, the rename is pushed to the server, no empty draft rows are created, and local FTS search finds the answer.
- Visual check of the empty state with no server configured: it says to connect a server and Send is disabled.

Boundaries: all of the above is debug/loopback evidence. The two native scripts need an unlocked Secret Service (they store and delete one synthetic credential) and are not part of `scripts/verify-workspace.sh`, so `verify-workspace.sh` alone no longer exercises a streamed turn natively. Not re-run today: release build, Qt 6.8 Podman gate, Arch package build/verify (its historical-database probe was removed from the scripts and is unrun), `cargo deny`/notices.

## Legacy data

None is supported. The Local Only/Temporary policies, the historical-schema and legacy-queue migrations (with their fixtures and `scripts/test-native-schema-upgrade.sh`), the provider-profile table and the Direct generation route were removed on 2026-12-04, along with the author's own local database (the app recreates an empty one). Schema version bookkeeping is intentionally absent until a release needs it. Any provider API key left in the Secret Service by earlier builds is orphaned and can be deleted by hand. Restoring a remotely deleted chat now re-uploads it as a new remote chat.

## Open gates

Unchanged by the scope change unless noted. See `ROADMAP.md` for detail.

- Remote deletion recognition when the exact-chat GET returns 401; undiagnosed live rename `Conflict`; server create idempotency/adoption; genuine outage and live Qt-worker recovery.
- Hosted CI and repository creation (deferred to user-approved publication; do not push).
- Third-party notices: regenerate the bundle after dropping the provider crate; linux-keyutils attribution still blocked on upstream.
- Re-run the Arch package build/verify and the Qt 6.8 container gate: the last artifacts contain the Direct code and are stale. Broader Wayland/HiDPI/theme acceptance.
- Stale docs listed in `ROADMAP.md`.
- Out of scope: packaged/rendered performance measurement, small-display behavior.
