# Local Arch package, installation and recovery

**Pre-release:** local source snapshots only. The intended GitHub repository has
not been created. Repository creation, pushing, hosted CI, AUR submission and
public release require the user's later publication approval. This document is
not a production-readiness claim.

## Build and verify without changing the host

Requirements on the development host: rootless Podman, Bash, GNU tar,
`sha256sum`, and `desktop-file-validate`. Build output must be outside the repo.

```sh
bash scripts/build-arch-package.sh "$HOME/.cache/omarchy-owui-package"
bash scripts/verify-arch-package.sh "$HOME/.cache/omarchy-owui-package"
```

The build script archives an explicit source allowlist, excluding `.env`, Git,
build trees and SQLite files. It renders `packaging/arch/PKGBUILD.in` with the
actual archive SHA-256, then invokes non-root `makepkg` inside an Arch Podman
image. `cargo build --locked --release`, workspace tests and QML tests run there.
A digest pins the base image, but rolling Arch repositories and Cargo downloads
still require network access; this is not a bit-for-bit reproducible/offline
build. Review the generated recipe and `.SRCINFO` alongside the artifact.

The separate lifecycle probe installs only into a disposable container. It
checks the actual installed release binary, standalone startup, settings reopen,
cold D-Bus activation, upgrade to a second package revision and uninstall,
including synthetic SQLite/config preservation. A separate populated historical
fixture copies the native M1 schema from commit
`e425223cd83e1b40137a514d9a535d4b43b0194c`. The probe preserves its bytes through
revision upgrade/uninstall and ordinarily launches the installed release on a
private clone, checking original history/provider fields, private defaults,
search backfill and integrity. This is a tested native-history baseline, not
provenance of an actual historical release package or blanket support for older
queue/credential schemas. Reopen process observation is not a UI-ready assertion.
No host package, display, personal
profile, host D-Bus socket or Secret Service is exposed. Ignored live tests do
not run. `namcap` provides additional package/recipe inspection; inspect its
warnings rather than treating its exit code alone as a clean bill of health.
The minimal official Arch image excludes documentation by default; the probe
uses a private pacman config with an exception only for this app's packaged
guides. It does not change host pacman settings. A user's own NoExtract rules
can likewise omit guides intentionally without changing the native executable.

## Installed layout

| File | Purpose |
|---|---|
| `/usr/bin/omarchy-owui` | Native release executable |
| `/usr/share/applications/omarchy-owui.desktop` | Standalone launcher |
| `/usr/share/icons/hicolor/scalable/apps/omarchy-owui.svg` | Launcher icon |
| `/usr/share/dbus-1/services/org.omarchy.OmarchyChat.service` | Absolute-path cold activation |
| `/usr/share/licenses/omarchy-owui/LICENSE` | MIT license |
| `/usr/share/licenses/omarchy-owui/THIRD_PARTY_NOTICES.txt` | Locked-graph license inventory |
| `/usr/share/licenses/omarchy-owui/third-party/` | Pinned original attribution/provenance supplements |
| `/usr/share/omarchy-owui/omarchy-plugin/` | Optional plugin template, not enabled |
| `/usr/share/doc/omarchy-owui/omarchy-plugin.md` | Plugin reference |
| `/usr/share/doc/omarchy-owui/install-arch.md` | Packaged install/recovery guide |

Runtime dependencies are `gcc-libs`, `glibc`, `qt6-base`, `qt6-declarative`,
`qt6-wayland`, `dbus`, `sqlite` and `hicolor-icon-theme`. A working, unlocked
Linux Secret Service provider is
needed to save credentials; GNOME Keyring is one option, not a compulsory
replacement for an existing provider. There is no plaintext fallback.
The supported Open WebUI protocol evidence is **0.11.4**, not a promise of
compatibility with every server version. The accepted preflight GET-to-POST
race remains a known synchronization limitation.
The MIT choice covers this project's own code, not a relicensing of its
dependencies. The Cargo Linux policy passes and a verified-byte inventory plus
pinned original attribution supplements are bundled. Original linux-keyutils
license-file/owner-year evidence remains unresolved and explicitly labeled; this
still blocks claiming complete distribution attribution or publishing a release.
Dynamic/native runtime license/source obligations remain separate.

## Manual installation and upgrade (when explicitly approved)

```sh
sudo pacman -U /path/to/omarchy-owui-0.1.0-1-x86_64.pkg.tar.zst
omarchy-owui
```

Stop the application before upgrading. Back up its local state before a
schema-changing version upgrade. Install the reviewed newer artifact using
`pacman -U`; the package has no hooks that erase data or change user shell,
Hyprland bindings, themes or plugin settings. An older manually installed
`~/.local/bin/omarchy-owui` can shadow `/usr/bin/omarchy-owui`; check
`command -v omarchy-owui` before testing the packaged application.

A user-level D-Bus descriptor under
`${XDG_DATA_HOME:-$HOME/.local/share}/dbus-1/services/` can override the packaged
system descriptor. Inspect and back up a prior development descriptor before
explicitly removing/replacing it; this package never changes it. Ordinary
standalone launch does not require the shell plugin.

## Optional plugin (explicit opt-in only)

```sh
plugin="$HOME/.config/omarchy/plugins/omarchy-owui.chat"
test ! -e "$plugin" || { printf 'Existing plugin: review it instead of overwriting\n' >&2; exit 1; }
mkdir -p "$(dirname "$plugin")"
cp -r /usr/share/omarchy-owui/omarchy-plugin "$plugin"
omarchy-shell shell rescanPlugins
omarchy plugin enable omarchy-owui.chat
```

The packaged D-Bus descriptor is already installed; do not copy a competing
user descriptor. No global Hyprland shortcut is installed. Review the template
before enabling it: it runs in the shell process. User-customized copies do not
update automatically when the native package upgrades. Actual bar clicks,
The user has verified the installed bar click, anchor placement, no-flash cold
start, hide/show, Pop out/return, scale/monitor behavior, standalone launch and
plugin-free operation. Small-display behavior is out of scope.

## Data, backups and failure recovery

Local SQLite history lives under
`${XDG_DATA_HOME:-$HOME/.local/share}/omarchy-owui/client.sqlite3`.
Credentials live in Secret Service, not that database. Close the application
before making a filesystem backup; preserve the whole application data
directory, including any SQLite WAL/SHM sidecars. Keep backups private because
history may contain sensitive prompts/answers. A database backup alone does not
back up keyring credentials. Unsent persistent drafts/preferences also reside
in local storage; Temporary histories remain process-memory-only.

If startup fails, verify the packaged binary's dependency resolution, then run
it from a terminal. Do not delete history or reset the desktop as a repair.
For credential errors, unlock/check the existing Secret Service provider and
retry explicitly. Do not put keys in config files or SQLite.

An interrupted Direct generation retains its persisted partial text and offers
manual recovery. For Open WebUI/unknown routes, inspect remote history/tasks
before resubmitting; restart never automatically replays a prompt. An ambiguous
remote create fails closed to Conflict to avoid a duplicate POST. Observed
remote divergence also blocks uploads; explicit new-copy resolution preserves
the original remote chat. Confirmed remote deletion is recoverable locally;
restore returns the chat to Local Only and does not silently recreate it.
These rules do not close the remaining full Qt-worker/live recovery gates.

## Uninstall

```sh
sudo pacman -R omarchy-owui
```

This removes packaged files, not local history, credentials or manually enabled
plugin copies. Explicitly disable the optional plugin if you enabled it, and
review your own copied files before removing them. Do not delete user data or
keyring entries merely to uninstall the executable.
