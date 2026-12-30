#!/bin/bash
set -eu
[[ "$WAYLAND_DISPLAY" == lumen-test && "$GSETTINGS_BACKEND" == keyfile ]]
cat > "$XDG_DATA_HOME/applications/lumen-proof.desktop" <<DESKTOP
[Desktop Entry]
Name=Lumen Smoke Probe
Type=Application
Exec=/usr/bin/touch "$HOME/launched"
Icon=utilities-terminal
StartupNotify=false
DESKTOP
