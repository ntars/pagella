#!/usr/bin/env bash
# merge + split 往返
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN math '\frac{{a}}{{b}}' -o "$TMP/f1.pdf" --math latex
$BIN math 'x^2' -o "$TMP/f2.pdf" --math latex
$BIN merge "$TMP/f1.pdf" "$TMP/f2.pdf" -o "$TMP/m.pdf"
$BIN info "$TMP/m.pdf" > "$TMP/out.txt"
grep -q 'pages=2' "$TMP/out.txt"
$BIN split "$TMP/m.pdf" --pages 1-1 -o "$TMP/parts"
test -f "$TMP/parts/page-0001.pdf" || ls "$TMP/parts" | grep -q .
