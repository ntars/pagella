#!/usr/bin/env bash
# epub → pdf
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN convert corpus/selfhosted-epub/epub-001.epub -o "$TMP/a.pdf"
$BIN info "$TMP/a.pdf" --json > "$TMP/out.txt"
grep -q '"pages":' "$TMP/out.txt"