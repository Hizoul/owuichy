# Roadmap

Authoritative scope: `PROJECT_GOAL.md`. Do not add features outside it without approval.

**Scope change (2026-12-04): Owuichy is a pure Open WebUI client.** Direct inference (OpenAI-compatible/Ollama providers, provider profiles, the Direct/Open WebUI route selector) was removed from the code. This roadmap was rewritten accordingly. The previous, much longer milestone log (including every Direct-era verification record and the 2026-10 live-probe history) is preserved in git history at `0b4d43b`; evidence below is carried forward only where it still describes shipped behavior.

## Status by area

| Area | Status | Evidence |
|---|---|---|
| Open WebUI protocol, auth, capability discovery | Verified (Open WebUI 0.11.4) | Protocol crate tests; live disposable-chat probes (credential-gated, ignored by default) |
| Sync: import, upload, readback, remote-snapshot preflight, durable outbox with retry | Verified; known limits below | App-core/storage tests, mock servers, live probes, native Qt loopback recovery fixtures |
| Web Search turns, source normalization and rendering | Verified | Live search, sources readback, QML/Rust rendering tests |
| Ordinary Open WebUI turns (task stream, Stop, Edit & Resubmit, regenerate, branches) | Verified | App-core tests, native end-to-end smoke (below) |
| Interrupted-generation and ambiguous-create recovery | Verified on loopback and app-test-binary live probes; Qt-worker live and genuine-outage open | `scripts/test-native-sync-worker-recovery.sh` |
| Rename, local FTS5 search, incremental history, delete | Verified | Storage/app-core tests, native end-to-end smoke; deletion goes to the server first |
| Keyboard-first controls, Omarchy-native look | Implemented and user-reviewed | QML suite; user acceptance (`02e601e` and later UX commits) |
| Omarchy presentation (bar click, anchor, Pop out, plugin-free) | Verified complete by user | Visual acceptance 2026-10 |
| Packaging (Arch), containerized CI | Local gates pass; hosted CI not run | `docs/install-arch.md`, `docs/container-ci.md` |
| Direct inference, provider profiles, Local Only/Temporary policies, legacy migrations | **Removed (2026-12-04)** | n/a |

## Approved product decisions

1. **New chats:** with a server configured, new conversations are Synced to it, with Search available when the server reports the capability. Search stays a per-turn control and never permanently changes a conversation.
2. **Remote deletion:** mirror confirmed Open WebUI deletion into recoverable local trash. Never recreate the remote chat automatically; Restore is an explicit action that uploads the chat again as a new remote chat (there is no local-only restore). Never infer deletion from an auth failure, network error or incomplete listing. No automatic permanent purge; restore or permanent removal is explicit.
3. **Reasoning:** synchronize reasoning losslessly in a separately rendered representation, across all branches; never strip or flatten it.
4. **Keyboard UX:** hybrid Tab/arrows and Vim navigation outside editors, configurable shortcuts, layered Escape, searchable action palette on `?`; Enter sends, Shift+Enter newline; literal typing untouched in editors.
5. **History:** page older chats incrementally and keep full-history search.
6. **Layout:** no persistent sidebar; full-screen history; startup on an empty draft that only becomes a conversation on first send.
7. **No policies, no legacy:** every conversation syncs to the configured server; there are no Local Only or Temporary chats and no migration code for older databases. The cache may be reset at will.
8. **Distribution:** Omarchy/Arch first (native package, desktop entry/icon, D-Bus activation, optional thin plugin). The app must stay launchable without the plugin.
9. **Deferred:** native folder/pin/tag management (remote metadata is still preserved), image/multimodal attachments, follow-up suggestions (needs protocol research first).

## Open decisions

- **Offline behavior of the first message** when the server is unreachable: today the send fails with a recoverable draft. Queueing unsent turns is not planned.
- **Schema versioning:** there is deliberately none yet. Before any release that real users keep data across, add a schema version and migrations; until then a changed schema means deleting the cache database.

## Release gates still open

Sync correctness and safety
- App-level recognition of remote deletion on servers whose exact-chat GET returns 401 instead of 404/410 (the client fails closed; live recognition is unverified).
- The live rename `Conflict` seen in 2026-10 (`live_upload_reads_back_exact_chat_then_deletes_only_its_probe`) is undiagnosed; a later run stopped at `WebSearchUnavailable`.
- Server create idempotency/adoption is unknown; ambiguous creates are quarantined as Conflict rather than guessed.
- The GET-to-POST race on updates is accepted as Won't fix (no conditional writes in the API).
- Genuine remote outage and live Qt-worker recovery are not evidenced (loopback and client-side fault injection only).

Release and distribution
- Hosted CI has never run: no repository exists yet (`https://github.com/hizoul/owui-desktop` is the intended name). Do not push or publish without approval.
- Complete third-party notices, including linux-keyutils original attribution (blocked on upstream files); regenerate the notices bundle after the 2026-12-04 dependency removal.
- Broader platform matrix (Wayland/HiDPI/theme) and a refreshed packaged-release pass: the last Arch package artifact predates the scope change and still contains the Direct code.
- Packaged/rendered performance measurement is explicitly out of scope.

Docs
- `docs/architecture.md`, `docs/conduit-feature-parity.md`, `docs/install-arch.md`, `docs/container-ci.md`, `docs/keyboard-ux-design.md`, `docs/dependency-policy.md` and the ADRs still describe Direct/Hybrid behavior in places. They are historical until revised.

## Verification

Run these before committing a change; record failures instead of weakening a gate.

| Command | Covers | Needs |
|---|---|---|
| `bash scripts/verify-workspace.sh` | fmt, workspace tests, clippy, release build, QML suite (158 cases), native smoke | Qt 6 (`QMAKE`) |
| `bash scripts/smoke-native-app.sh` | QML suite, presentation/settings persistence, new-chat defaults, title wrap, normal startup | Qt 6 |
| `bash scripts/test-native-openwebui-smoke.sh` | **End-to-end against a stateful Open WebUI mock:** the real Qt app sends from the empty draft, a Synced chat is created remotely, the answer streams and is imported, the rename reaches the server, and local search finds it; asserts remote requests and SQLite state | unlocked Secret Service |
| `bash scripts/test-native-sync-worker-recovery.sh` | Outage retry, active-lease recovery, persisted task reconciliation, Qt-owned generation SIGKILL/relaunch with no replay, ambiguous-create quarantine, all against a loopback mock | unlocked Secret Service |
| Credential-gated live tests (`-- --ignored`) | Real Open WebUI account, disposable chats only, exact-ID cleanup | `OWUI_API_KEY`, network |

Rules: use only the test account and one disposable chat per live probe; never call broad history reconciliation against a real account for a single-chat probe; do not change desktop configuration, install packages, push or publish without permission; keep mock evidence, live evidence and genuine-outage evidence labelled separately.

## History

- 2026-12-04: scope change to a pure Open WebUI client; Direct code, provider UI, Local Only/Temporary policies, legacy migrations/fixtures and the Direct-based smoke scenarios removed; Restore now re-uploads; mock-OWUI end-to-end smoke added; docs rewritten.
- Earlier work (spike, direct client, hybrid sync, search, production chat, parity, Omarchy, hardening log): see git history before `0b4d43b`.
