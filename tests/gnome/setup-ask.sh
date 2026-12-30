#!/bin/bash
# Stage the mock client, the broker and the bridge from tests/gnome/ask.sh.
set -eu
"$(dirname "$0")/setup-windows.sh"
extensions=$XDG_DATA_HOME/gnome-shell/extensions
mkdir -p "$extensions/agents@a5os" "$HOME/.local/bin"
cp /tmp/ask/desktop.js "$extensions/agents@a5os/"
# The prompt and the top bar have their own checks.
cat > "$extensions/agents@a5os/extension.js" <<'JS'
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import {Desktop} from './desktop.js';
export default class Test extends Extension {
    enable() { this.desktop = new Desktop(); }
    disable() { this.desktop.destroy(); }
}
JS
echo '{"uuid":"agents@a5os","name":"Agents test","description":"Fixture","shell-version":["51"]}' \
    > "$extensions/agents@a5os/metadata.json"
gsettings set org.gnome.shell enabled-extensions \
    "['lumen@local', 'lumen-test-observer@local', 'agents@a5os']"
gsettings set org.a5os.agents default-client claude
cp /tmp/ask/client "$HOME/.local/bin/claude"
# The mock looks for its orders beside the home folder.
ln -s /tmp/ask/mock "$HOME/../mock"
printf '[D-BUS Service]\nName=org.a5os.Actions\nExec=/tmp/ask/broker\n' \
    > "$XDG_DATA_HOME/dbus-1/services/org.a5os.Actions.service"
