#!/usr/bin/env bash
# 公文模板排版（GB/T 9704-2012）
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
printf '# 通知\n正文内容\n' > "$TMP/notice.md"
$BIN typeset --template gongwen-notice "$TMP/notice.md" -o "$TMP/notice.pdf"
$BIN info "$TMP/notice.pdf" > "$TMP/out.txt"
grep -q 'pages=1' "$TMP/out.txt"