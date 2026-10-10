# Optional Omarchy Chat bar plugin (packaged installation)

The native app works standalone. This template is not enabled by package
installation and contains no credentials, networking or conversation storage.

Review `/usr/share/omarchy-owui/omarchy-plugin/` before explicitly opting in:

```sh
plugin="$HOME/.config/omarchy/plugins/omarchy-owui.chat"
test ! -e "$plugin" || { printf 'Existing customized plugin: review instead of overwriting\n' >&2; exit 1; }
mkdir -p "$(dirname "$plugin")"
cp -r /usr/share/omarchy-owui/omarchy-plugin "$plugin"
omarchy-shell shell rescanPlugins
omarchy plugin enable omarchy-owui.chat
```

The package already installs the D-Bus activation descriptor. Do not copy a
competing user service file. No global Hyprland binding is installed. Package
upgrades do not overwrite your enabled user plugin copy; review/update it
explicitly. Bar clicks toggle the full native window; Pop out keeps the same
conversation and background work. Actual bar placement, scaled monitors and
Pop out still require live user acceptance.

For install, upgrade, backups, recovery and uninstall, read the packaged
`/usr/share/doc/omarchy-owui/install-arch.md`. Disable a copied plugin explicitly
if uninstalling the native executable; uninstall does not delete user copies,
conversation data or keyring credentials.
