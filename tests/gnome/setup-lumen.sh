#!/bin/bash
set -eu
[[ "$WAYLAND_DISPLAY" == lumen-test && "$GSETTINGS_BACKEND" == keyfile ]]
root=$(realpath "$(dirname "$0")"/../..)
"$root/scripts/install" --enable
"$root/scripts/workspaces"
desktop-file-validate "$XDG_DATA_HOME/applications/io.github.lumen.Launcher.desktop"
"$root/tests/gnome/fixture.sh"
dest="$XDG_DATA_HOME/gnome-shell/extensions/lumen-test-observer@local"
mkdir -p "$dest"
cp "$root"/tests/gnome/observer/* "$dest/"
gsettings set org.gnome.shell enabled-extensions "['lumen@local', 'lumen-test-observer@local']"
