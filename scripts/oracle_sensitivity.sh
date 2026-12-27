#!/usr/bin/env bash
# Wrapper for the U7 oracle sensitivity gate (see scripts/oracle_sensitivity.py).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 "$ROOT/scripts/oracle_sensitivity.py" "$@"
