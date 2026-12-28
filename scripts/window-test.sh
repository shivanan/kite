#!/bin/bash
# Drives a real Kite window with real key presses and clicks. Hands off for about 45 seconds.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(ioreg -n Root -d1)" == *'CGSSessionScreenIsLocked"=Yes'* ]]; then
  echo "Unlock the screen first: macOS gives locked windows no focus." >&2
  exit 2
fi
VITE_SELFTEST=1 bunx tauri build --debug --no-bundle 2>&1 | { grep -E 'error|Built' || true; }
KITE_SELFTEST=1 "${CARGO_TARGET_DIR:-target}/debug/kite" 2> >(grep -v 'could not create directory' >&2) &
pid=$!
# Short sleeps, so no long one outlives the test and holds the terminal open.
( for _ in {1..120}; do sleep 1; done; kill "$pid" 2>/dev/null && echo "FAIL  window test hung" ) & watchdog=$!
status=0; wait "$pid" || status=$?
kill "$watchdog" 2>/dev/null || true
exit "$status"
