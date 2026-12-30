#!/bin/bash
# Run a command in a disposable GNOME 51 Wayland session. The setup command
# (if set) runs before the private bus starts, so it can install D-Bus services.
set -eu
sandbox=$(mktemp -d)
# Bus-activated helpers can still be closing their sockets as the bus exits.
cleanup() {
    rm -rf -- "$sandbox" 2>/dev/null || { sleep .2; rm -rf -- "$sandbox"; }
}
trap cleanup EXIT
mkdir -p "$sandbox"/{home,run,config,cache,data/applications,data/dbus-1/services}
chmod 700 "$sandbox/run"
if ! env -i HOME="$sandbox/home" USER="$(id -un)" PATH=/usr/bin:/bin LANG=C.UTF-8 \
    XDG_CONFIG_HOME="$sandbox/config" XDG_CACHE_HOME="$sandbox/cache" \
    XDG_DATA_HOME="$sandbox/data" XDG_RUNTIME_DIR="$sandbox/run" \
    XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=GNOME \
    LIBGL_ALWAYS_SOFTWARE=1 GSETTINGS_BACKEND=keyfile WAYLAND_DISPLAY=lumen-test \
    PYTHONPATH="$(dirname "$(realpath "$0")")" PYTHONDONTWRITEBYTECODE=1 \
    bash -eu -s -- "${GNOME_TEST_SETUP:-}" "$@" 2>"$sandbox/errors" <<'SETUP'
if [[ -n "$1" ]]; then "$1"; fi
shift
exec dbus-run-session -- bash -eu -s -- "$@" <<'RUN'
gnome-shell --headless --virtual-monitor 1280x720@60 --no-x11 \
    --wayland-display lumen-test >"$HOME/shell.log" 2>&1 &
shellpid=$!
finish() {
    if [[ $? -ne 0 ]]; then tail -80 "$HOME/shell.log" >&2; fi
    kill "$shellpid" || true
    wait "$shellpid" || true
}
trap finish EXIT
gdbus wait --session --timeout 12 org.gnome.Shell
sleep 2
"$@"
RUN
SETUP
then
    tail -150 "$sandbox/errors" >&2
    exit 1
fi
