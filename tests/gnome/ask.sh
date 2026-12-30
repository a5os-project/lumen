#!/usr/bin/env bash
# Ask in a private GNOME session with the real Shell extension, the real action
# broker and its Shell bridge. The client and systemd are the fixtures of
# tests/ask.sh. No network. Build Lumen and desktop/broker in release mode first.
set -euo pipefail
cd "$(dirname "$0")/../.."
here=$PWD
broker=$(realpath "${CARGO_TARGET_DIR:-../desktop/target}/release/a5os-broker")
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
mkdir -p dist/ask "$root"/{mock,units,xml,tmp} "$root"/usr/{bin,lib/a5os,share/a5os/agents,share/glib-2.0/schemas}
cp crates/ask/tests/system/systemd-run "$root/usr/bin/systemd-run"
cp crates/ask/tests/system/systemd-run "$root/usr/bin/systemctl"
cp crates/ask/tests/system/agent-sandbox "$root/usr/bin/agent-sandbox"
cp crates/ask/tests/system/client "$root/client"
touch "$root/usr/lib/a5os/agent-sandbox" "$root/mock/sandbox-claude"
cp crates/ask/tests/claude-stream.jsonl "$root/stream"
cp "$broker" "$root/broker"
packages=../packages/a5os-desktop/usr/share
cp "$packages/a5os/agents/clients.json" "$root/usr/share/a5os/agents/"
cp "$packages/gnome-shell/extensions/agents@a5os/desktop.js" "$root/"
# Lumen reads the schema of Ask from the system, like every other one.
cp /usr/share/glib-2.0/schemas/*.xml "$root/xml/"
cp "$packages"/glib-2.0/schemas/*agents*.xml "$root/xml/"
glib-compile-schemas --targetdir="$root/usr/share/glib-2.0/schemas" "$root/xml"
# Shell needs a system bus. This one is empty.
cat > "$root/system.conf" <<'BUS'
<busconfig>
  <listen>unix:path=/run/dbus/system_bus_socket</listen>
  <apparmor mode="disabled"/>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS
# The session's own dbus-daemon asks AppArmor through /sys.
if ! timeout 60s bwrap --ro-bind / / --dev /dev --proc /proc --bind /sys /sys --tmpfs /tmp --tmpfs /run --dir /run/dbus \
    --bind "$root" /tmp/ask --bind "$here/dist/ask" "$here/dist/ask" \
    --overlay-src /usr --overlay-src "$root/usr" --ro-overlay /usr \
    --unshare-net --unshare-pid --unshare-ipc --die-with-parent --chdir "$here" \
    --setenv GNOME_TEST_SETUP "$here/tests/gnome/setup-ask.sh" --setenv TMPDIR /tmp/ask/tmp \
    bash -c 'dbus-daemon --config-file=/tmp/ask/system.conf --fork
        exec tests/gnome/session.sh /usr/bin/python3 tests/gnome/ask.py'
then
    # A session that was stopped could not print these itself.
    tail -n 60 "$root"/tmp/tmp.*/{errors,home/shell.log} >&2 2>/dev/null || true
    exit 1
fi
