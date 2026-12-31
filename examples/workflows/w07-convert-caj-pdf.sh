#!/usr/bin/env bash
# caj → pdf 并抽取文本
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN convert corpus/cn/caj/caj-001.caj -o "$TMP/a.pdf"
$BIN text "$TMP/a.pdf" > "$TMP/out.txt"
grep -q '中原能源集团' "$TMP/out.txt"