#!/usr/bin/env bash
# OFD 签章 + 验签
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
IN="$(ls corpus/selfhosted/files/first/docx/公文/*.docx | head -1)"
$BIN convert "$IN" -o "$TMP/a.ofd"
SECRET="0707070707070707070707070707070707070707070707070707070707070707"
$BIN ofd sign "$TMP/a.ofd" -o "$TMP/signed.ofd" --secret "$SECRET"
$BIN ofd verify-sign "$TMP/signed.ofd" > "$TMP/out.txt"
grep -q '"valid":true' "$TMP/out.txt"