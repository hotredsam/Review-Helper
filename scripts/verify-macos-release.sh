#!/bin/bash
set -euo pipefail

version="${1:?usage: verify-macos-release.sh VERSION}"
app="src-tauri/target/release/bundle/macos/Review Helper.app"

if [[ ! -d "$app" ]]; then
  echo "Expected app bundle not found: $app" >&2
  exit 1
fi

dmg_count="$(find src-tauri/target/release/bundle/dmg -maxdepth 1 -type f -name '*.dmg' -print | wc -l | tr -d ' ')"
if [[ "$dmg_count" -ne 1 ]]; then
  echo "Expected exactly one DMG, found $dmg_count." >&2
  exit 1
fi
dmg="$(find src-tauri/target/release/bundle/dmg -maxdepth 1 -type f -name '*.dmg' -print | sort | head -n 1)"

codesign --verify --deep --strict --verbose=2 "$app"
signature="$(codesign --display --verbose=4 "$app" 2>&1)"
grep -q '^Authority=Developer ID Application:' <<<"$signature"
grep -q '^Runtime Version=' <<<"$signature"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=4 "$app"

codesign --verify --strict --verbose=2 "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=4 "$dmg"

zip="Review-Helper-${version}-macos-arm64.app.zip"
ditto -c -k --keepParent "$app" "$zip"
shasum -a 256 "$zip" "$dmg" > SHA256SUMS
shasum -a 256 -c SHA256SUMS
