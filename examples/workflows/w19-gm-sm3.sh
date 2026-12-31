#!/usr/bin/env bash
# 国密 SM3 摘要
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN gm sm3 corpus/cn/x06/x06-001.pdf > "$TMP/sm3.txt"
grep -qE '^[0-9a-f]{64}' "$TMP/sm3.txt" 
