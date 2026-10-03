# Omarchy integration research

**Status:** Design research only; no desktop/system files changed.

## Boundary
The main product is a normal native Linux application. A separate, disposable shell integration may provide a bar button, summon/show-hide, quick chat/recent chats, model/sync/generation status through a narrow IPC boundary. It must not contain inference, SQLite, credentials, provider/Open WebUI networking, search, or sync logic.

## Current shell model found in upstream documentation
Omarchy's shell documentation describes one long-running Quickshell process with QML plugin kinds (including bar-widget, panel, menu, service) and shell IPC. Third-party plugin discovery uses a manifest and QML entry point; documented lower-level shell commands include `omarchy-shell shell toggle <id> <payloadJson>`, `call`, `listPlugins`, and `rescanPlugins`. These interfaces are version-sensitive and depend on installed Omarchy release.

## Proposed integration
- Keep core app independent and useful without Omarchy.
- Prefer D-Bus for app status/control IPC if suitable; evaluate Unix sockets only if D-Bus proves impractical.
- Treat shell plugin as presentation/control adapter. Send narrow requests to app IPC and consume sanitized status; do not grant it secrets or durable app state.
- A Quickshell/QML plugin, if implemented, remains optional and separately packaged.

## Open questions for implementation milestone
- Inspect installed Omarchy version and its actual plugin manifest/IPC schemas before writing a plugin.
- Decide D-Bus service name, methods, ownership, activation, and disconnect semantics alongside IPC crate design.
- Verify how user-installed plugin source is managed and avoid modifying system Omarchy configuration during app build/test.

## Sources
- Omarchy shell README (upstream `quattro` branch): https://github.com/omacom/omarchy/blob/quattro/shell/README.md
- Omarchy project repository: https://github.com/omacom/omarchy

## Milestone 0 update
The hybrid/search protocol spike did not modify Omarchy configuration or desktop files. Shell integration remains a later thin adapter behind app IPC.

## Milestone 1 update
The native app, SQLite repository, Secret Service adapter, and direct provider UI did not modify Omarchy shell or system configuration. Omarchy integration remains not started and must stay a disposable shell/IPC boundary.
