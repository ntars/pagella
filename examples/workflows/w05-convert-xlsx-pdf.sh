#!/usr/bin/env bash
# xlsx → pdf
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
IN="$(ls corpus/selfhosted/files/first/xlsx/*/*.xlsx | head -1)"
$BIN convert "$IN" -o "$TMP/a.pdf"
$BIN text "$TMP/a.pdf" > "$TMP/out.txt"
grep -q 'Sheet:' "$TMP/out.txt"