#!/usr/bin/env bash
set -euo pipefail
trap 'printf "Arch lifecycle assertion failed at line %s (status %s)\n" "$LINENO" "$?" >&2' ERR
# Run only inside the disposable package-test container, never on the host.
[[ -f /run/.containerenv ]] || { printf 'Refusing package lifecycle test outside Podman\n' >&2; exit 1; }
package_dir="${1:?package artifact directory required}"
package="$package_dir/omarchy-owui-0.1.0-1-x86_64.pkg.tar.zst"
[[ -f "$package" ]]
profile="$(mktemp -d)"
trap 'rm -rf "$profile"' EXIT
export XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/state"
export XDG_RUNTIME_DIR="$profile/runtime"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/omarchy-owui" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
printf 'preserved-config\n' > "$XDG_CONFIG_HOME/user-sentinel"
printf 'preserved-data\n' > "$XDG_DATA_HOME/omarchy-owui/user-sentinel"
config_hash="$(sha256sum "$XDG_CONFIG_HOME/user-sentinel")"
data_hash="$(sha256sum "$XDG_DATA_HOME/omarchy-owui/user-sentinel")"

# The official minimal Arch image excludes documentation by default. Use a
# private config with an app-doc exception, not a change to host pacman config.
while IFS= read -r line || [[ -n "$line" ]]; do
    printf '%s\n' "$line"
    if [[ "$line" =~ ^NoExtract[[:space:]]*= ]]; then
        printf 'NoExtract = !usr/share/doc/omarchy-owui/*\n'
    fi
done < /etc/pacman.conf > "$profile/pacman.conf"

pacman --config "$profile/pacman.conf" -U --noconfirm "$package"
for file in /usr/bin/omarchy-owui /usr/share/applications/omarchy-owui.desktop \
    /usr/share/icons/hicolor/scalable/apps/omarchy-owui.svg \
    /usr/share/dbus-1/services/org.omarchy.OmarchyChat.service \
    /usr/share/licenses/omarchy-owui/LICENSE \
    /usr/share/licenses/omarchy-owui/THIRD_PARTY_NOTICES.txt \
    /usr/share/licenses/omarchy-owui/third-party/CXX-QT-0.10.0-ATTRIBUTIONS.txt \
    /usr/share/licenses/omarchy-owui/third-party/async-stream-0.3.6-LICENSE \
    /usr/share/doc/omarchy-owui/install-arch.md \
    /usr/share/doc/omarchy-owui/omarchy-plugin.md \
    /usr/share/omarchy-owui/omarchy-plugin/manifest.json; do
    [[ -s "$file" ]] || { printf 'Missing installed package file: %s\n' "$file" >&2; exit 1; }
done
notice_text="$(< /usr/share/licenses/omarchy-owui/THIRD_PARTY_NOTICES.txt)"
[[ "$notice_text" == *"Carl Lerche"* && "$notice_text" == *"David Tolnay"* ]]
[[ "$notice_text" == *"linux-keyutils 0.2.5 remains"* ]]
plugin_guide="$(< /usr/share/doc/omarchy-owui/omarchy-plugin.md)"
[[ "$plugin_guide" == *"/usr/share/omarchy-owui/omarchy-plugin/"* ]]
desktop-file-validate /usr/share/applications/omarchy-owui.desktop
if ldd /usr/bin/omarchy-owui | /usr/bin/grep -q 'not found'; then
    printf 'Missing packaged runtime library\n' >&2; exit 1
fi

# Standalone release binary, no plugin or personal profile.
set +e
dbus-run-session -- timeout 3s /usr/bin/omarchy-owui > "$profile/standalone.log" 2>&1
standalone_status=$?
set -e
[[ "$standalone_status" -eq 124 ]]
[[ -s "$XDG_DATA_HOME/omarchy-owui/client.sqlite3" ]]
# Persisted release-QML settings and local synthetic history across launches.
dbus-run-session -- env OMARCHY_OWUI_PRESENTATION=omarchy \
    OMARCHY_OWUI_SMOKE_TEST=1 timeout 10s /usr/bin/omarchy-owui \
    --smoke-presentation --smoke-settings-write > "$profile/settings-write.log" 2>&1
/usr/bin/grep -q SETTINGS_WRITE_READY "$profile/settings-write.log"
dbus-run-session -- env OMARCHY_OWUI_PRESENTATION=omarchy \
    OMARCHY_OWUI_SMOKE_TEST=1 timeout 10s /usr/bin/omarchy-owui \
    --smoke-presentation --smoke-settings-read > "$profile/settings-read.log" 2>&1
/usr/bin/grep -q SETTINGS_PERSISTED_READY "$profile/settings-read.log"

# Cold activation uses the installed absolute-path descriptor on a private bus.
dbus-run-session -- bash -c '
    set -euo pipefail
    busctl --user call org.omarchy.OmarchyChat /org/omarchy/OmarchyChat \
        org.omarchy.OmarchyChat1 Toggle > "$XDG_DATA_HOME/activation-result"
    [[ "$(< "$XDG_DATA_HOME/activation-result")" == "b true" ]]
    read -r type pid < <(busctl --user call org.freedesktop.DBus \
        /org/freedesktop/DBus org.freedesktop.DBus GetConnectionUnixProcessID \
        s org.omarchy.OmarchyChat)
    [[ "$type" == u && "$pid" =~ ^[0-9]+$ ]]
    kill "$pid"
'

# Upgrade to a second package revision using the same tested source build.
upgrade="$package_dir/omarchy-owui-0.1.0-2-x86_64.pkg.tar.zst"
[[ -f "$upgrade" ]]
before_db="$(sqlite3 "$XDG_DATA_HOME/omarchy-owui/client.sqlite3" '.dump')"
historical_db="$XDG_DATA_HOME/omarchy-owui/historical.sqlite3"
sqlite3 "$historical_db" < /historical.sql
historical_hash="$(sha256sum "$historical_db")"
pacman --config "$profile/pacman.conf" -U --noconfirm "$upgrade"
historical_after="$(sha256sum "$historical_db")"
[[ "$historical_after" == "$historical_hash" ]]
bash /schema-probe.sh /usr/bin/omarchy-owui /historical.sql "$historical_db"
[[ "$(pacman -Q omarchy-owui)" == 'omarchy-owui 0.1.0-2' ]]
[[ "$(sqlite3 "$XDG_DATA_HOME/omarchy-owui/client.sqlite3" '.dump')" == "$before_db" ]]
[[ "$(sha256sum "$XDG_CONFIG_HOME/user-sentinel")" == "$config_hash" ]]
[[ "$(sha256sum "$XDG_DATA_HOME/omarchy-owui/user-sentinel")" == "$data_hash" ]]

pacman --config "$profile/pacman.conf" -R --noconfirm omarchy-owui
[[ ! -e /usr/bin/omarchy-owui ]]
[[ ! -e /usr/share/dbus-1/services/org.omarchy.OmarchyChat.service ]]
historical_after="$(sha256sum "$historical_db")"
[[ "$historical_after" == "$historical_hash" ]]
[[ "$(sqlite3 "$XDG_DATA_HOME/omarchy-owui/client.sqlite3" '.dump')" == "$before_db" ]]
[[ "$(sha256sum "$XDG_CONFIG_HOME/user-sentinel")" == "$config_hash" ]]
[[ "$(sha256sum "$XDG_DATA_HOME/omarchy-owui/user-sentinel")" == "$data_hash" ]]
[[ ! -e "$XDG_CONFIG_HOME/omarchy/plugins/omarchy-owui.chat" ]]
printf 'ARCH_PACKAGE_LIFECYCLE_PASSED: install, standalone, settings reopen, cold D-Bus, revision upgrade, uninstall, data/config preservation\n'
