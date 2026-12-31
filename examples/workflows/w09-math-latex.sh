#!/usr/bin/env bash
# LaTeX 公式 → pdf
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${PAGELLA_BIN:-}" ] && [ -x "${PAGELLA_BIN}" ]; then BIN="${PAGELLA_BIN}"
elif [ -x ./target/debug/pagella ]; then BIN=./target/debug/pagella
elif [ -x ./target/release/pagella ]; then BIN=./target/release/pagella
else echo "no pagella binary; run: cargo build -p pagella-cli" >&2; exit 1; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
$BIN math '\frac{{a}}{{b}}' -o "$TMP/f.pdf" --math latex
$BIN info "$TMP/f.pdf" > "$TMP/out.txt"
grep -q 'pages=1' "$TMP/out.txt"