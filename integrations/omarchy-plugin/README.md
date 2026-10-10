# Omarchy Chat shell adapter

This is an optional, disposable Quickshell adapter. It contains no conversation,
provider, credential, network, or synchronization logic. The native Rust/Qt app
owns all durable and sensitive state.

## Install locally

For the native Arch package, use `docs/install-arch.md`: it already installs the
absolute-path D-Bus descriptor and ships this plugin as an optional template in
`/usr/share/omarchy-owui/omarchy-plugin/`. Do not copy a competing user activation
descriptor or overwrite a customized plugin. The development/source procedure
below is separate from packaged installation.

Review the plugin files, then copy the directory into Omarchy's user plugin
location and enable it:

```sh
cp -r integrations/omarchy-plugin "$HOME/.config/omarchy/plugins/omarchy-owui.chat"
omarchy-shell shell rescanPlugins
omarchy plugin enable omarchy-owui.chat
install -Dm644 integrations/omarchy-plugin/org.omarchy.OmarchyChat.service \
  "${XDG_DATA_HOME:-$HOME/.local/share}/dbus-1/services/org.omarchy.OmarchyChat.service"
```

The activation file assumes the installed native executable is named
`omarchy-owui` and is available on `PATH`. For a development build, edit its
`Exec=` line to the absolute path of the built executable.

The bar button directly toggles the full native chat window; there is no
intermediate panel. The first bar presentation is floating and positioned near
the bar icon. **Pop out** switches that same window to a regular compositor-
managed window without replacing the conversation or stopping background work.
After pop-out, the bar hides/shows the managed window by default. The app's
Omarchy settings view can instead make the bar return it to anchored floating
mode. The D-Bus activation file starts the app on demand with its Omarchy
presentation mode enabled and the initial window hidden until the bar request
is applied.

Outside an Omarchy/Hyprland session, the app remains a regular Qt window. For
development, set `OMARCHY_OWUI_PRESENTATION=omarchy` to force the Omarchy
presentation path and `OMARCHY_OWUI_PRESENTATION=native` disables it.

## Optional global shortcut

The app's `Ctrl+Shift+Space` shortcut works while its window is focused. For an
Omarchy/Hyprland global summon/toggle shortcut, add this binding to your
user-managed Hyprland bindings (do not edit packaged Omarchy defaults):

```ini
bind = SUPER, A, exec, busctl --user call org.omarchy.OmarchyChat /org/omarchy/OmarchyChat org.omarchy.OmarchyChat1 Toggle
```

The D-Bus activation file also lets this binding start the app on demand.
Choose another unused key chord if `SUPER+A` conflicts with your setup.

The D-Bus contract is:

- Bus name: `org.omarchy.OmarchyChat`
- Object path: `/org/omarchy/OmarchyChat`
- Interface: `org.omarchy.OmarchyChat1`
- Methods: `Present() -> bool`, `Hide() -> bool`, `Toggle() -> bool`,
  `ToggleAt(i, i) -> bool`, `PopOut() -> bool`

This plugin runs unsandboxed inside `omarchy-shell`; inspect it before enabling.
