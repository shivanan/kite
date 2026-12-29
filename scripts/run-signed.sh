#!/bin/bash
# Cargo runs programs through this, see .cargo/config.toml. Only those that read the Keychain are signed.
set -euo pipefail
program=$1; shift
case "$(basename "$program")" in
  kite | risk_check)
    source "$(dirname "$0")/signing.sh"
    name=$(certificate "Apple Development")
    if [[ -n "$name" ]]; then
      sign "$name" "$program" 2>&1 | { grep -v "replacing existing signature" || true; } >&2 || echo "Kite could not be signed, so macOS may ask for the Keychain." >&2
    fi ;;
esac
exec "$program" "$@"
