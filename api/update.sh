#!/bin/sh
# Regenerate api/extension_api.json with the given Godot binary.
# Usage: api/update.sh /path/to/godot
set -eu
godot="${1:?usage: api/update.sh /path/to/godot}"
dir=$(mktemp -d)
(cd "$dir" && "$godot" --headless --dump-extension-api >/dev/null)
mv "$dir/extension_api.json" "$(dirname "$0")/extension_api.json"
rmdir "$dir"
grep -m1 -A6 '"header"' "$(dirname "$0")/extension_api.json"
