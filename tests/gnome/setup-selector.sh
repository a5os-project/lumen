#!/bin/bash
set -eu
"$(dirname "$0")/setup-lumen.sh"
# During rapid Enter tests, limit activations to harmless local fixtures.
for entry in /usr/share/applications/*.desktop; do
    printf '[Desktop Entry]\nHidden=true\n' > "$XDG_DATA_HOME/applications/${entry##*/}"
done
