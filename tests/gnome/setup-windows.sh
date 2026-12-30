#!/bin/bash
set -eu
"$(dirname "$0")/setup-selector.sh"
"$(dirname "$0")/window-fixture.sh"
gsettings set org.gnome.shell favorite-apps "['io.github.lumen.Paperclip.desktop']"
