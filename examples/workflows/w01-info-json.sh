#!/usr/bin/env bash
# info --json 打印 page 结构
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN info corpus/cn/x06/x06-001.pdf --json > "$TMP/info.json"
grep -q '"schema":"pagella.info/v1"' "$TMP/info.json"
grep -q '"pages":1' "$TMP/info.json"
