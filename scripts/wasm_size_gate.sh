#!/usr/bin/env bash
# wasm_size_gate.sh — checks the gzipped pagella-wasm package is <= 5 MiB (W-15).
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
WASM="${1:-examples/wasm/pkg/pagella_wasm_bg.wasm}"
if [[ ! -f "$WASM" ]]; then
    echo "SKIP: $WASM not built (run scripts/build_wasm.sh)"
    exit 0
fi
RAW=$(wc -c < "$WASM" | tr -d ' ')
GZ=$(gzip -9 -c "$WASM" | wc -c | tr -d ' ')
LIMIT=$((5 * 1024 * 1024))
echo "wasm raw=${RAW}B gzip=${GZ}B limit=${LIMIT}B"
if [[ "$GZ" -le "$LIMIT" ]]; then
    echo "ok: wasm size gate"
    exit 0
fi
echo "FAIL: gzipped wasm ${GZ}B exceeds ${LIMIT}B"
exit 1
