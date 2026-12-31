#!/usr/bin/env bash
# bench --suite scale：6 个 in-process 规模用例
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="$PAGELLA_BIN"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN bench --suite scale --json > "$TMP/scale.json"
grep -q '"suite":"scale"' "$TMP/scale.json"
grep -q '"cases_passed"' "$TMP/scale.json"
