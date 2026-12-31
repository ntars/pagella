#!/usr/bin/env bash
# validate --profile pdfa
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
set +e
$BIN validate corpus/cn/x06/x06-001.pdf --profile pdfa --json > "$TMP/v.json"
rc=$?
set -e
# 0 = valid, 3 = validation failed (still a well-formed pagella.validate/v1 report)
[ "$rc" -eq 0 ] || [ "$rc" -eq 3 ]
grep -q 'pagella.validate/v1' "$TMP/v.json"
