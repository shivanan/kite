#!/bin/bash
# Takes the pictures for the website again, from made-up mail in an invisible window, and saves them in site/.
set -euo pipefail
command -v cwebp > /dev/null || { echo "Needs cwebp: brew install webp" >&2; exit 1; }
cd "$(dirname "$0")/.."
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
VITE_SELFTEST=1 bunx tauri build --debug --no-bundle 2>&1 | { grep -E 'error|Built' || true; }
# The last line of the test is about links and doesn't matter here.
KITE_TOUR=1 KITE_SELFTEST=1 KITE_PICTURES="$folder" "${CARGO_TARGET_DIR:-target}/debug/kite" | grep -E 'INFO|FAIL.*(no email|Error)' || true
mkdir -p site/pictures
for picture in "$folder"/*.png; do
  cwebp -quiet -q 82 "$picture" -o "site/pictures/$(basename "$picture" .png).webp"
done
ls -l site/pictures
