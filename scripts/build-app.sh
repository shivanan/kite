#!/bin/bash
# Builds Kite.app and signs it with your own certificate, for use on this Mac.
# A signed app keeps the same identity after every build, so the Keychain asks only once.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  APPLE_SIGNING_IDENTITY=$(security find-identity -v -p codesigning | awk '/"/ {print $2; exit}')
fi
if [[ -z "$APPLE_SIGNING_IDENTITY" ]]; then
  echo "No signing certificate found. In Xcode: Settings > Accounts > Manage Certificates > + > Apple Development." >&2
  exit 1
fi
export APPLE_SIGNING_IDENTITY
bunx tauri build --bundles app
app="${CARGO_TARGET_DIR:-target}/release/bundle/macos/Kite.app"
codesign --verify --deep --strict "$app"
echo "Ready: $app"
echo "Quit Kite if it is running, then drag this to Applications."
