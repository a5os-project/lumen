#!/bin/bash
# The real browser, found the same way as on an installed system.
set -eu
"$(dirname "$0")/setup-selector.sh"
cp /var/lib/flatpak/exports/share/applications/org.chromium.Chromium.desktop "$XDG_DATA_HOME/applications/"
gsettings set org.gnome.desktop.wm.keybindings close "['<Super>w']"
# There is no keyring here. Chromium would wait for one before its first request.
config="$HOME/.var/app/org.chromium.Chromium/config"
mkdir -p "$config"
echo '--password-store=basic' > "$config/chromium-flags.conf"
