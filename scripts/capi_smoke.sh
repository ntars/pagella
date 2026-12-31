#!/usr/bin/env bash
# C ABI smoke test (MB-06): build pagella-capi, compile examples/embed/capi_smoke.c
# and run it against a corpus PDF.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

cargo build -q -p pagella-capi
LIB_DIR="$ROOT/target/debug"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

cc -I include examples/embed/capi_smoke.c -L "$LIB_DIR" -lpagella_capi -o "$TMP/capi_smoke"
OUT="$(DYLD_LIBRARY_PATH="$LIB_DIR" LD_LIBRARY_PATH="$LIB_DIR" \
    "$TMP/capi_smoke" corpus/cn/x06/x06-001.pdf "$TMP/page.png")"
printf '%s\n' "$OUT"
echo "$OUT" | grep -q "version="
echo "$OUT" | grep -qE "text_len=[1-9]"
if [[ ! -s "$TMP/page.png" ]]; then
  echo "FAIL: render produced no PNG" >&2
  exit 1
fi
echo "$OUT" | grep -q "render_ok"
echo "$OUT" | grep -q "error="
echo "PASS capi_smoke"
