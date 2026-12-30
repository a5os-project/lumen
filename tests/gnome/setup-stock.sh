#!/bin/bash
set -eu
[[ ${WAYLAND_DISPLAY:-} == lumen-test && ${GSETTINGS_BACKEND:-} == keyfile ]] || {
    echo "Use tests/gnome/session.sh to run the stock baseline" >&2
    exit 1
}
dest="$XDG_DATA_HOME/gnome-shell/extensions/lumen-test-observer@local"
mkdir -p "$dest"
cp "$(dirname "$0")"/observer/* "$dest/"
gsettings set org.gnome.shell enabled-extensions "['lumen-test-observer@local']"
