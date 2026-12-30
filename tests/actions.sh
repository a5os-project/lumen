#!/bin/bash
# Keep the launcher and its clipboard on a private display and bus. Only
# argument-recording fixtures are on the launcher's executable search path.
set -eu
cd "$(dirname "$0")/.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root"/{home,run,config,cache,data/applications,bin}
chmod 700 "$root/run"
env -i HOME="$root/home" USER="$(id -un)" PATH=/usr/bin:/bin LANG=C.UTF-8 \
    XDG_CONFIG_HOME="$root/config" XDG_CACHE_HOME="$root/cache" XDG_DATA_HOME="$root/data" \
    XDG_RUNTIME_DIR="$root/run" XDG_STATE_HOME="$root/state" GSETTINGS_BACKEND=keyfile \
    GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none LUMEN_TEST="$root" \
    xvfb-run -a dbus-run-session -- bash -eu <<'RUN'
        openbox >"$HOME/wm.log" 2>&1 &
        trap "kill $!" EXIT
        /usr/bin/python3 -I tests/actions.py
RUN
