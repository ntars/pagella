#!/usr/bin/env bash
# render 两次 + diff（应无差异）
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN render corpus/cn/x06/x06-001.pdf -o "$TMP/a" --dpi 72
$BIN render corpus/cn/x06/x06-001.pdf -o "$TMP/b" --dpi 72
$BIN diff "$TMP/a/page-0001.png" "$TMP/b/page-0001.png" --json > "$TMP/out.txt"
grep -q 'pagella.diff/v1' "$TMP/out.txt"