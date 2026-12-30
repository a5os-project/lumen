#!/usr/bin/env bash
# Install, change and remove web apps on an isolated display. The site is a local
# server and the browser is a fixture that only records its arguments.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -m 700 "$tmp"/{home,run,config,cache,data,state,bin}
mkdir -p "$tmp"/{config/gtk-4.0,data/applications,base/applications} dist/webapps
ln -s /usr/share/{glib-2.0,glycin-loaders,icons,mime,themes} "$tmp/base/"
if [[ -n ${LUMEN_FONT:-} ]]; then
    printf '[Settings]\ngtk-font-name=Sans %s\n' "$LUMEN_FONT" >"$tmp/config/gtk-4.0/settings.ini"
fi
env -i HOME="$tmp/home" USER="$(id -un)" PATH=/usr/bin:/bin LANG=C.UTF-8 \
    XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache" XDG_DATA_HOME="$tmp/data" \
    XDG_RUNTIME_DIR="$tmp/run" XDG_STATE_HOME="$tmp/state" GSETTINGS_BACKEND=keyfile \
    GDK_BACKEND=x11 GDK_DEBUG=no-portals GSK_RENDERER=cairo GTK_A11Y=atspi LUMEN_TEST="$tmp" \
    GIO_USE_VFS=local XDG_DATA_DIRS="$tmp/base" LUMEN_BIN="${CARGO_TARGET_DIR:-$PWD/target}/release/lumen" \
    LUMEN_SIZE="${LUMEN_SIZE:-1280x720}" timeout 90s xvfb-run -a \
    -s "-screen 0 ${LUMEN_SIZE:-1280x720}x24 -nolisten tcp" dbus-run-session -- bash -eu <<'RUN'
export AT_SPI_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
/usr/libexec/at-spi2-registryd >"$HOME/registry.log" 2>&1 &
registry=$!
openbox >"$HOME/wm.log" 2>&1 &
wm=$!
trap 'kill "$wm" "$registry" 2>/dev/null || true' EXIT
gdbus wait --session --timeout 5 org.a11y.atspi.Registry
/usr/bin/python3 -I tests/webapps.py
RUN
