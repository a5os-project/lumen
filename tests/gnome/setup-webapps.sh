#!/bin/bash
# Two web apps whose browser is a small GTK client with the window name that
# Chromium would use. One of them asks for a shortcut that is already taken.
set -eu
here=$(realpath "$(dirname "$0")")
app() { # slug, name, shortcut, workspace
    cat > "$XDG_DATA_HOME/applications/org.chromium.Chromium.webapp.$1.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=$2
Exec=/usr/bin/python3 "$here/webapp-window.py" chrome-$1.example__-Default "$2"
Icon=web-browser
StartupWMClass=chrome-$1.example__-Default
X-Lumen-WebApp=https://$1.example/
X-Lumen-Shortcut=$3
X-Lumen-Workspace=$4
DESKTOP
}
if [[ ${1-} == late ]]; then
    app late 'Late Arrival' '' 3
    exit
fi
"$here/setup-selector.sh"
app mail 'Quill Mail' '<Shift><Super>m' 3
app thief 'Shortcut Thief' '<Super>2' 99
