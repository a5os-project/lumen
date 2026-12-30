#!/usr/bin/env bash
# Install web apps and open them in the installed Chromium Flatpak. This checks
# the rule for window names, which only the browser decides. Run it after an
# update of Chromium. The home folder, the profiles and the site are disposable.
set -euo pipefail
cd "$(dirname "$0")/../.."
if ! flatpak info --system org.chromium.Chromium >/dev/null 2>&1; then
    echo 'This test needs org.chromium.Chromium from Flathub.' >&2
    exit 77
fi
# A Flatpak has a private /tmp, so the home folder of the test is elsewhere.
export TMPDIR=${XDG_CACHE_HOME:-$HOME/.cache}
GNOME_TEST_SETUP=tests/gnome/setup-webapps-chromium.sh timeout 100s \
    tests/gnome/session.sh /usr/bin/python3 tests/gnome/webapps_chromium.py
