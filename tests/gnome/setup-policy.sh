#!/bin/bash
# Stage recording-only actions. The test owns SessionManager on the private bus.
set -eu
here=$(dirname "$(realpath "$0")")
"$here/setup-selector.sh"
dir=$XDG_DATA_HOME/gnome-shell/extensions/lumen@local
sed -i 's|resource:///org/gnome/shell/misc/systemActions.js|./recording.js|' "$dir/extension.js"
grep -q "import \* as SystemActions from './recording.js'" "$dir/extension.js"
sed "s/'lock-screen', 'suspend'/'lock-screen', 'switch-user', 'suspend'/" \
    "$here/../../../tests/power/actions.js" > "$dir/recording.js"
cat >> "$dir/recording.js" <<'JS'
import Gio from 'gi://Gio';
const settings = new Gio.Settings({schema_id: 'org.gnome.desktop.lockdown'});
for (const [id, key] of [['switch-user', 'disable-user-switching'], ['logout', 'disable-log-out']])
    settings.bind(key, fixture, `can-${id}`, Gio.SettingsBindFlags.GET | Gio.SettingsBindFlags.INVERT_BOOLEAN);
JS
# No fallback helpers can run even if an extension regression hides the API.
mv "$HOME/.local/bin/lumen" "$HOME/.local/bin/lumen.bin"
cat > "$HOME/.local/bin/lumen" <<'SH'
#!/bin/sh
export PATH="$HOME/.local/bin"
exec "$0.bin" "$@"
SH
chmod 700 "$HOME/.local/bin/lumen"
