# Omarchy integration research

**Status:** M7 in progress; installed Omarchy 4.0.4 and Quickshell plugin conventions inspected. The disposable plugin is installed/enabled in the user's shell, and cold-start D-Bus activation has been verified. Visual confirmation of the panel's Pop out action remains pending.

## Boundary
The main product is a normal native Linux application. A separate, disposable shell integration may provide a bar button, summon/show-hide, quick chat/recent chats, model/sync/generation status through a narrow IPC boundary. It must not contain inference, SQLite, credentials, provider/Open WebUI networking, search, or sync logic.

## Current shell model found in installed Omarchy 4.0.4
One long-running Quickshell process loads third-party QML plugins from `~/.config/omarchy/plugins/<id>/`, with a `manifest.json` describing `bar-widget` and `panel` entry points. The shell exposes `omarchy-shell shell toggle <id> <payloadJson>` to summon/hide panels. `FloatingWindow` panels expose `open(payloadJson)` and `close()` lifecycle methods; window close should call the injected `shell.hide(id)` to keep shell state consistent. `Quickshell.execDetached` is present in installed plugins and is used for process/IPC calls. Plugin code is unsandboxed and should be reviewed before enabling.

## Proposed integration
- Keep core app independent and useful without Omarchy.
- The native app owns the D-Bus service `org.omarchy.OmarchyChat`, object `/org/omarchy/OmarchyChat`, interface `org.omarchy.OmarchyChat1`; `Present`, `Hide`, and `Toggle` are presentation-only methods.
- The app exposes `Ctrl+Shift+Space` as an in-app visibility toggle. A future Omarchy global keybinding can call the same D-Bus `Toggle` method; no system keybinding is installed by the app.
- The source plugin provides a small bar button and control panel. Its **Pop out to app window** action presents the same standalone native window rather than duplicating chat UI or owning conversation state.
- Treat shell plugin as presentation/control adapter. Send narrow requests to app IPC and consume sanitized status; do not grant it secrets or durable app state.
- A Quickshell/QML plugin, if implemented, remains optional and separately packaged.

## Remaining M7 checks
- Have the user verify the installed shell panel and its **Pop out to app window** button; source-level checks do not prove live shell click behavior.
- The optional global Hyprland shortcut snippet and D-Bus activation file are documented in the plugin README. No system binding is applied automatically.
- The local user-session D-Bus service descriptor was installed with an absolute development-binary path for this live test; packaged installs should use `Exec=omarchy-owui` with that executable on `PATH`.

## Sources
- Omarchy shell README (upstream `quattro` branch): https://github.com/omacom/omarchy/blob/quattro/shell/README.md
- Omarchy project repository: https://github.com/omacom/omarchy

## Milestone 0 update
The hybrid/search protocol spike did not modify Omarchy configuration or desktop files. Shell integration remains a later thin adapter behind app IPC.

## Milestone 1 update
The native app, SQLite repository, Secret Service adapter, and direct provider UI did not modify Omarchy shell or system configuration. Omarchy integration remains not started and must stay a disposable shell/IPC boundary.

## Milestone 7 D-Bus presentation slice
The app registers the user-session D-Bus name and exposes only `Present`, `Hide`, and `Toggle` on `org.omarchy.OmarchyChat1`. Requests cross onto the Qt UI thread before changing window visibility; the D-Bus method returns true only after that UI dispatch acknowledges the update. Requests still queued after five seconds are cancelled rather than applied late; an already-started UI action waits for its acknowledgement. Every `Present`, including for an already-visible window, requests activation; hiding does not stop inference or background work. `Ctrl+Shift+Space` toggles the same native window. This is not itself a global shortcut registration; the optional user-installed Hyprland binding example is documented in the adapter README. No user/system configuration is changed by build or tests.

## Milestone 7 source adapter
Added `integrations/omarchy-plugin/` with a manifest declaring one bar-widget and one panel entry point. The bar button summons the panel via the installed `omarchy-shell` IPC wrapper. The panel contains only `busctl` calls to the app-owned presentation API; **Pop out to app window** presents the canonical native window. A D-Bus activation descriptor starts the native executable if it is not running. `integrations/omarchy-plugin/README.md` documents manual installation and a user-managed Hyprland binding (`SUPER+A` example). The plugin is installed/enabled and the activation service is installed for the live test; user-visible panel behavior still needs confirmation.
