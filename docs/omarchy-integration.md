# Omarchy integration research

**Status:** M7 verified complete against installed Omarchy 4.0.4 and the local plugin. The app opens the full native Qt UI directly from the bar and switches that same window between anchored-floating and normal compositor-managed modes. Palette reads run off the UI thread, stale theme results are ignored, and Hyprland presentation failures are surfaced in the window header. The user verified the installed bar click, anchor placement, cold start without tiling/reflow, hide/show, Pop out/return, standalone launch and plugin-free operation. Small-display behavior is out of scope.

## Boundary
The main product is a normal native Linux application and remains the only chat UI. The disposable shell integration is presentation-only: it sends an icon-relative bar toggle over app-owned D-Bus and contains no inference, SQLite, credentials, provider/Open WebUI networking, search, or sync logic. The app reads the active Omarchy `colors.toml` palette when available and remains usable with its native fallback palette elsewhere.

The locally tested native Arch package installs an absolute-path activation
descriptor under `/usr/share/dbus-1/services/` and an optional plugin template
under `/usr/share/owuichy/`; it never copies/enables user plugins or edits
desktop configuration. Installed release standalone launch and private-bus cold
activation pass in a disposable Arch runtime container. The user separately
verified live bar-click/placement/Pop out behavior. See `install-arch.md`.

## Current shell model found in installed Omarchy 4.0.4
One long-running Quickshell process loads third-party QML plugins from `~/.config/omarchy/plugins/<id>/`, with a `manifest.json` describing `bar-widget` and `panel` entry points. The shell exposes `omarchy-shell shell toggle <id> <payloadJson>` to summon/hide panels. `FloatingWindow` panels expose `open(payloadJson)` and `close()` lifecycle methods; window close should call the injected `shell.hide(id)` to keep shell state consistent. `Quickshell.execDetached` is present in installed plugins and is used for process/IPC calls. Plugin code is unsandboxed and should be reviewed before enabling.

## Implemented presentation flow
- The app owns the D-Bus service `org.omarchy.OmarchyChat`, object `/org/omarchy/OmarchyChat`, interface `org.omarchy.OmarchyChat1`; `Present`, `Hide`, `Toggle`, `ToggleAt(i, i)`, and `PopOut` are presentation-only methods.
- A bar click sends the icon's global position with `ToggleAt`; before that request can map a new surface, the app arms a named, session-only Hyprland rule for its initial title. The rule floats/sizes the first map, is disabled as soon as the app window is identified, and is not written to Hyprland configuration. The app keeps the anchored window transparent until its current float/resize/move request completes, then reveals it clamped to the monitor work area. Float, move and fitted resize use Hyprland's window-addressed Lua dispatchers so they target the chat window rather than whichever window happens to be active. No intermediate control panel or second chat frontend is opened.
- **Pop out** changes that same window to a regular compositor-managed window. By default, later bar clicks hide/show it; an app settings checkbox can instead return it to anchored floating mode.
- `Ctrl+Shift+Space` remains an in-app shortcut. No global shortcut or user Hyprland configuration is installed by the app.
- The D-Bus activation service launches the app hidden in Omarchy presentation mode. The native app remains independently launchable outside Omarchy/Hyprland; `OWUICHY_PRESENTATION=omarchy|native` is available as a development override.
- Theme colors are read from the active Omarchy palette at startup and every 2 seconds in all presentation modes (serial-fenced, off the UI thread). The plugin receives no credentials or durable app state.

## M7 acceptance — user verified
- The installed app/plugin passed user visual acceptance for actual bar clicks, anchor placement, cold start without tiling/reflow, hide/show, Pop out/return, standalone launch and plugin-free operation.
- Anchored presentation computes fitted dimensions from the selected monitor's logical work area, issues a Hyprland resize before clamping/moving, and permits Qt to honor compact sizes down to 480×360 logical pixels. The bar coordinate helper uses the installed Omarchy coordinate conversion and a 2-logical-pixel gap. Small-display layout/interaction is out of scope.
- `cargo test -p owuichy`, `cargo clippy -p owuichy --all-targets -- -D warnings`, rustfmt, native QML/history smoke, palette smoke, `qmllint`, `omarchy plugin validate`, and `git diff --check` have passed for the source tree.
- A local cold-start `busctl` call exposed `ToggleAt` and `PopOut`, returned `b true`, and reported the app PID. The isolated headless activation attempt is not part of the smoke script because the session manager inherited desktop portal/display state rather than the test's offscreen environment.
- No active user shell plugin or Hyprland configuration was modified during this source change. The optional global shortcut and manual install steps remain in the plugin README.

## Sources
- Omarchy shell README (upstream `quattro` branch): https://github.com/omacom/omarchy/blob/quattro/shell/README.md
- Omarchy project repository: https://github.com/omacom/omarchy

## Milestone 0 update
The hybrid/search protocol spike did not modify Omarchy configuration or desktop files. Shell integration remains a later thin adapter behind app IPC.

## Milestone 1 update
The native app, SQLite repository, Secret Service adapter, and direct provider UI did not modify Omarchy shell or system configuration. Omarchy integration remains not started and must stay a disposable shell/IPC boundary.

## Milestone 7 D-Bus presentation slice
The app registers the user-session D-Bus name and exposes only presentation controls on `org.omarchy.OmarchyChat1`. Requests cross onto the Qt UI thread before changing window state; D-Bus replies acknowledge the UI dispatch. Every `Present`, including for an already-visible window, requests activation; hiding does not stop inference or background work. `Ctrl+Shift+Space` toggles the same native window. This is not itself a global shortcut registration; the optional user-installed Hyprland binding example is documented in the adapter README. No user/system configuration is changed by build or tests.

## Milestone 7 source adapter
`integrations/omarchy-plugin/` declares only a bar-widget entry point. The bar button calls the app-owned `ToggleAt` method directly; the former intermediate panel was removed. The app's **Pop out** control switches the same native window to a normal compositor-managed mode. A D-Bus activation descriptor starts the app on demand with Omarchy presentation enabled and the initial window hidden. `integrations/omarchy-plugin/README.md` documents manual installation, the mode preference, theme override, and a user-managed Hyprland binding (`SUPER+A` example). Live installed-shell appearance and Pop out behavior remain pending confirmation.

Theme palette reads are asynchronous and serial-fenced so a slower earlier read cannot overwrite a newer theme; unavailable palettes keep the native fallback. Hyprland presentation errors are returned from the worker and displayed in the app header rather than discarded. This source-level error display does not replace live compositor acceptance.

## Theme adaptation: comparison with rusty-hermes and rusty-bui
- **Source.** All three read the live Omarchy state (`<state>/omarchy/current/theme/colors.toml`). rusty-hermes (`theme/omarchy.rs`) parses it with legacy-name and ANSI fallbacks; rusty-bui is a shell plugin and takes colors from Omarchy's `Commons.Color` instead of parsing the file.
- **Scheme colors from Omarchy.** Background, foreground, accent, muted and urgent come from the palette, with the same name chain as rusty-hermes: `background`/`bg`/`color0`, `foreground`/`fg`/`color7`, `accent`/`color4`, `muted`/`color8` (else foreground), `red`/`color1`.
- **Control chrome from `shell.toml`.** owuichy also reads the theme's `shell.toml` (`[controls]`, `[font]`, `[popups]`, `[menu]`, `[tooltip]`) and serializes it as `AppBackend.theme_shell`; the QML `OTheme` object resolves it into the same state tokens the Omarchy shell's own kit uses (`Commons/Style.qml`): normal/hover-cursor/focus/selected fill and border colors with their alphas and widths, `pressed-fill-alpha`, `selection-fill-alpha`, `[font] base-size`. The app's controls (`OButton`, `OTextField`, `OTextArea`, `OComboBox`, `OCheckBox`, `OIconButton`) are built on the unstyled `QtQuick.Templates` bases and paint those tokens, so they match the desktop: square corners, the `monospace` fontconfig alias, a faint foreground fill at rest, a 1px border and a keyboard-focus ring. A theme that mirrors the hover border for focus at low alpha (Omarchy's generated default) gets the accent as its focus ring, the same rule rusty-hermes applies. A missing or broken `shell.toml` keeps Omarchy's defaults and never fails the palette.
- **Message rendering and syntax colors.** Replies are rendered from Markdown in Rust (`markdown.rs`, GFM tables, task lists, strikethrough, alerts, footnotes, definition lists, bare-URL links; raw HTML and remote images are dropped) into the HTML subset Qt's rich text understands. Fenced code goes through `highlight.rs`, a dependency-free lexer for about sixty language names that emits theme-neutral token classes (`k` keyword, `s` string, `c` comment, ...). The backend passes the palette's named hues from `colors.toml` (`red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `orange`, `bright_*`, falling back to the numbered ANSI slots) as `AppBackend.theme_syntax`; `OTheme.richTextStyle` turns them into a `<style>` block prepended to each message, so switching the Omarchy theme recolors code and links without re-rendering anything. Themes with no hues get colors derived from foreground and accent. Code boxes use a table-level `bgcolor` placeholder that `OTheme.paintCode` replaces with a tint of the live foreground, because Qt only fills text lines for CSS backgrounds.
- **Surfaces.** rusty-hermes derives surfaces from `lighter_background`/`darker_background`; rusty-bui uses foreground tints. owui uses foreground tints (6% surface, 3% alt, 18% border) for its panels and the shell's `[popups]`/`[menu]` tokens for popups, tooltips and dialogs.
- **Urgent (deliberate deviation).** rusty-hermes keeps the DEFAULT status set fixed and never takes status colors from the scheme. owui takes `red` as its urgent role, as rusty-bui does with `Commons.Color.urgent`, so error text follows the theme. Success, warning and info are not used by owui.
- **Fallback.** Any unusable palette (missing required key, non-hex or shorthand value, unreadable file) keeps the neutral fixed palette for the whole app, as in rusty-hermes. A missing or unreadable file is not an error.
- **Refresh.** Reads are asynchronous and serial-fenced, so a slower older read cannot overwrite a newer theme. The 2-second timer now runs in every presentation mode, not only when the bar integration is enabled, so standalone runs follow theme changes too.
