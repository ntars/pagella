#!/usr/bin/env bash
# docx → ofd（含 zip 包）
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
IN="$(ls corpus/selfhosted/files/first/docx/公文/*.docx | head -1)"
$BIN convert "$IN" -o "$TMP/a.ofd"
test -s "$TMP/a.ofd"
unzip -l "$TMP/a.ofd" > "$TMP/list.txt" 2>/dev/null || true
grep -q 'OFD.xml' "$TMP/list.txt" 
