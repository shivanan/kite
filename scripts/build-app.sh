#!/bin/bash
# Builds Kite.app.
#   ./scripts/build-app.sh           for this Mac
#   ./scripts/build-app.sh --share   a disk image for other Macs, checked by Apple. See docs/SIGNING.md.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/signing.sh
notary=(--keychain-profile "${KITE_NOTARY_PROFILE:-kite}")
# GitHub keeps it in a Keychain of its own.
[[ -n "${KITE_NOTARY_KEYCHAIN:-}" ]] && notary+=(--keychain "$KITE_NOTARY_KEYCHAIN")
share=; [[ "${1:-}" == --share ]] && share=yes

kind="Apple Development"; [[ $share ]] && kind="Developer ID Application"
name=$(certificate "$kind")
if [[ -z "$name" ]]; then
  echo "No \"$kind\" certificate found. docs/SIGNING.md says how to make one." >&2
  exit 1
fi
if [[ $share ]] && ! xcrun notarytool history "${notary[@]}" > /dev/null 2>&1; then
  echo "Apple's checking service isn't set up, or can't be reached. docs/SIGNING.md says how." >&2
  exit 1
fi

target=()
folder="${CARGO_TARGET_DIR:-target}"
if [[ $share ]]; then
  # For Apple and Intel processors.
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  target=(--target universal-apple-darwin)
  folder="$folder/universal-apple-darwin"
fi
# Signed below instead.
env -u APPLE_SIGNING_IDENTITY -u APPLE_CERTIFICATE bunx tauri build --bundles app ${target[@]+"${target[@]}"}
app="$folder/release/bundle/macos/Kite.app"
stamp=--timestamp=none; [[ $share ]] && stamp=--timestamp
sign "$name" "$app" --options runtime $stamp
codesign --verify --deep --strict "$app"

if [[ ! $share ]]; then
  echo "Ready: $app"
  echo "Quit Kite if it is running, then drag this to Applications."
  exit
fi

version=$(awk -F'"' '/"version"/ { print $4; exit }' src-tauri/tauri.conf.json)
image="$folder/release/bundle/Kite-$version.dmg"
contents=$(mktemp -d)
trap 'rm -rf "$contents"' EXIT
cp -R "$app" "$contents/"
ln -s /Applications "$contents/Applications"
hdiutil create -quiet -ov -volname Kite -srcfolder "$contents" -format UDZO "$image"
codesign --force --sign "$name" --timestamp "$image"
echo "Sending it to Apple to be checked. This can take a few minutes."
xcrun notarytool submit "$image" "${notary[@]}" --wait
xcrun stapler staple "$image"
spctl --assess --type open --context context:primary-signature --verbose "$image"
echo "Ready to share: $image"
