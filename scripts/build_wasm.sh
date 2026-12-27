#!/usr/bin/env bash
# Builds the pagella-wasm package for browsers (W-15).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
cargo build -p pagella-wasm --target wasm32-unknown-unknown --release
wasm-bindgen target/wasm32-unknown-unknown/release/pagella_wasm.wasm \
    --out-dir examples/wasm/pkg --target web
ls -l examples/wasm/pkg/pagella_wasm_bg.wasm
echo "serve examples/wasm with: python3 -m http.server --directory examples/wasm 8080"
