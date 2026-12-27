#!/usr/bin/env bash
# wasm_smoke.sh — builds the wasm package (if needed) and runs a headless
# browser smoke test of examples/wasm/smoke.html (W-15).
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ ! -f examples/wasm/pkg/pagella_wasm.js ]]; then
    bash scripts/build_wasm.sh >/dev/null || { echo "FAIL: wasm build"; exit 1; }
fi

PORT=$(( (RANDOM % 10000) + 20000 ))
python3 -m http.server "$PORT" --directory examples/wasm >/tmp/pagella_wasm_http.log 2>&1 &
SERVER_PID=$!
cleanup() { kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; }
trap cleanup EXIT
sleep 1

CHROME="${CHROME_BIN:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
if [[ ! -x "$CHROME" ]]; then
    CHROME="$(command -v chromium || command -v google-chrome || true)"
fi
if [[ -z "$CHROME" || ! -x "$CHROME" ]]; then
    echo "SKIP: no Chrome/Chromium found; set CHROME_BIN"
    exit 0
fi

DOM="$("$CHROME" --headless=new --disable-gpu --no-sandbox --virtual-time-budget=10000 \
    --dump-dom "http://127.0.0.1:$PORT/smoke.html" 2>/dev/null)"
if echo "$DOM" | grep -q 'PAGELLA_WASM_OK:'; then
    echo "ok: wasm smoke $(echo "$DOM" | grep -o 'PAGELLA_WASM_OK:[^<]*' | head -1)"
    exit 0
fi
echo "FAIL: wasm smoke did not report PAGELLA_WASM_OK"
exit 1
