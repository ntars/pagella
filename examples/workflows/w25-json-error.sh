#!/usr/bin/env bash
# --json 错误输出：合法 JSON + 退出码 2（usage）
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="$PAGELLA_BIN"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
set +e
$BIN bench --json > "$TMP/err.json" 2>/dev/null
rc=$?
set -e
[ "$rc" -eq 2 ]
grep -q '"code":"E2"' "$TMP/err.json"
grep -q '"error"' "$TMP/err.json"
