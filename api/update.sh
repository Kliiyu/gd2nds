#!/bin/sh
# Regenerate api/extension_api.json with the given Godot binary, which
# must be the Godot version gd2nds targets (see api/README.md).
# Usage: api/update.sh /path/to/godot
set -eu
want="4.7.1.stable"
godot="${1:?usage: api/update.sh /path/to/godot}"
# Resolve the binary before changing directory, so a relative path works.
case "$godot" in
    */*)
        [ -f "$godot" ] || { echo "error: $godot not found" >&2; exit 1; }
        godot="$(cd "$(dirname "$godot")" && pwd)/$(basename "$godot")" ;;
esac
if ! version=$("$godot" --version 2>/dev/null); then
    echo "error: can't run $godot --version" >&2
    exit 1
fi
version=$(printf '%s\n' "$version" | head -n1)
case "$version" in
    "$want".*|"$want") ;;
    *) echo "error: $godot is Godot $version; gd2nds pins Godot $want" >&2; exit 1 ;;
esac
out="$(cd "$(dirname "$0")" && pwd)/extension_api.json"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
(cd "$dir" && "$godot" --headless --dump-extension-api >/dev/null)
mv "$dir/extension_api.json" "$out"
grep -m1 -A6 '"header"' "$out"
