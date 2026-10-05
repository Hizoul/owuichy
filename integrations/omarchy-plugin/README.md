# Omarchy Chat shell adapter

This is an optional, disposable Quickshell adapter. It contains no conversation,
provider, credential, network, or synchronization logic. The native Rust/Qt app
owns all durable and sensitive state.

## Install locally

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

The plugin adds a bar button that toggles its small controls panel. In that
panel, **Pop out to app window** calls the app-owned D-Bus `Present` method,
raising the same standalone native window and preserving the existing chat
state. **Hide app window** hides that window without stopping background work.
The D-Bus activation file starts the native app on demand if it is not already
running, including after the app window has been closed.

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
- Methods: `Present() -> bool`, `Hide() -> bool`, `Toggle() -> bool`

This plugin runs unsandboxed inside `omarchy-shell`; inspect it before enabling.
