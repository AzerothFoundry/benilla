#!/bin/bash
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"
out="${1:-$scripts/../../../dist/Realm Companion.dmg}"
[[ "$out" == *.dmg && ! -e "$out" ]] || { echo "Choose a new .dmg path" >&2; exit 1; }
mkdir -p "$(dirname "$out")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
stage="$work/image"
app="$stage/Realm Companion.app"
"$scripts/package-macos.sh" "$app"
codesign --verify --deep --strict "$app"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "Realm Companion" -fs HFS+ -format UDZO -srcfolder "$stage" "$work/installer.dmg"
hdiutil verify -quiet "$work/installer.dmg"
mv -n "$work/installer.dmg" "$out"
test ! -e "$work/installer.dmg"
printf '%s\n' "$out"
