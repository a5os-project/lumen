#!/usr/bin/env bash
# Ask with a mock client, a recording systemd-run and fake desktop services.
# The parts run at the same time, each in a sandbox of its own: no network, no
# access to the real session, and nothing is writable except a scratch folder.
# Name parts to run only those. The part “idle” takes two minutes and runs only
# by name. Captures are written to dist/ask.
set -euo pipefail
cd "$(dirname "$0")/.."
here=$PWD
if [[ ${1:-} == --part ]]; then
    export AT_SPI_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
    /usr/libexec/at-spi2-registryd >"$HOME/../registry.log" 2>&1 &
    openbox >"$HOME/../wm.log" 2>&1 &
    gdbus wait --session --timeout 5 org.a11y.atspi.Registry
    exec /usr/bin/python3 -I tests/ask.py "$2"
fi

run() {
    local part=$1 size=1280x720 root status=0
    local limit=110
    case $part in
        small) size=360x480 ;;
        sandbox) limit=150 ;;
        idle) limit=170 ;;
    esac
    root=$(mktemp -d)
    mkdir -m 700 "$root"/{home,run,config,cache,data,state,bin,mock,units,schemas,usr}
    mkdir -p "$root"/{config/gtk-4.0,data/applications,home/.local/bin}
    mkdir -p "$root"/usr/{bin,share/a5os/agents,lib/a5os}
    cp crates/ask/tests/system/client "$root/home/.local/bin/claude"
    cp crates/ask/tests/system/client "$root/home/.local/bin/codex"
    cp crates/ask/tests/system/systemd-run "$root/usr/bin/systemd-run"
    cp crates/ask/tests/system/systemd-run "$root/usr/bin/systemctl"
    cp crates/ask/tests/system/agent-sandbox "$root/usr/bin/agent-sandbox"
    # The sandbox is installed while the target exists.
    ln -s "$root/helper" "$root/usr/lib/a5os/agent-sandbox"
    touch "$root/helper" "$root/mock/sandbox-claude" "$root/mock/sandbox-codex"
    cp crates/ask/tests/claude-stream.jsonl "$root/stream"
    cp ../packages/a5os-desktop/usr/share/a5os/agents/clients.json "$root/usr/share/a5os/agents/"
    glib-compile-schemas --strict --targetdir="$root/schemas" \
        ../packages/a5os-desktop/usr/share/glib-2.0/schemas 2>/dev/null ||
        { cp ../packages/a5os-desktop/usr/share/glib-2.0/schemas/*agents*.xml "$root/schemas/"
          glib-compile-schemas "$root/schemas"; }
    # It can start no services, and its AppArmor check would need to write.
    cat > "$root/bus.conf" <<'BUS'
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <apparmor mode="disabled"/>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS
    env -i HOME="$root/home" USER="$(id -un)" PATH=/usr/bin:/bin LANG=C.UTF-8 TZ=UTC \
        XDG_CONFIG_HOME="$root/config" XDG_CACHE_HOME="$root/cache" XDG_DATA_HOME="$root/data" \
        XDG_RUNTIME_DIR="$root/run" XDG_STATE_HOME="$root/state" GSETTINGS_BACKEND=keyfile \
        GSETTINGS_SCHEMA_DIR="$root/schemas" GDK_BACKEND=x11 GDK_DEBUG=no-portals \
        GDK_DISABLE=gl,vulkan GSK_RENDERER=cairo GTK_A11Y=atspi GIO_USE_VFS=local G_DEBUG=fatal-criticals \
        ASK_UNITS="$root/units" LUMEN_TEST="$root" LUMEN_SIZE="$size" \
        LUMEN_BIN="${CARGO_TARGET_DIR:-$here/target}/release/lumen" \
        timeout ${limit}s bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp --perms 1777 --dir /tmp/.X11-unix --tmpfs /run \
            --bind "$root" "$root" --bind "$here/dist/ask" "$here/dist/ask" \
            --overlay-src /usr --overlay-src "$root/usr" --ro-overlay /usr \
            --unshare-net --unshare-pid --unshare-ipc --die-with-parent --chdir "$here" \
            xvfb-run -a -s "-screen 0 ${size}x24 -nolisten tcp -extension GLX" \
            dbus-run-session --config-file="$root/bus.conf" -- \
            bash tests/ask.sh --part "$part" >"$root/log" 2>&1 || status=$?
    sed "s/^/$part: /" "$root/log"
    rm -rf -- "$root"
    return "$status"
}

mkdir -p dist/ask
if (( ! $# )); then set -- states misses failures plans approved sandbox timeout small looks; fi
jobs=()
for part; do
    run "$part" &
    jobs+=($!)
done
failed=0
for job in "${jobs[@]}"; do wait "$job" || failed=1; done
exit "$failed"
