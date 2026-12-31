#!/usr/bin/env bash
# WASM npm package smoke test (MB-06): build the wasm package, npm pack it,
# install the tarball into a temp dir and call it from Node (ESM).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

bash scripts/build_wasm.sh >/dev/null 2>&1
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
(cd examples/wasm/pkg && npm pack --pack-destination "$TMP" >/dev/null 2>&1)
(cd "$TMP" && npm init -y >/dev/null 2>&1 && npm install ./pagella-wasm-1.0.0.tgz >/dev/null 2>&1)

cat > "$TMP/smoke.mjs" << 'SMOKE'
import fs from 'node:fs';
import { initSync, version, text_extract } from 'pagella-wasm';
initSync({ module: fs.readFileSync('node_modules/pagella-wasm/pagella_wasm_bg.wasm') });
const v = version();
if (!v.startsWith('1.')) throw new Error('bad version ' + v);
const bytes = fs.readFileSync(process.argv[2]);
const text = text_extract(new Uint8Array(bytes));
if (!text.includes('Filter')) throw new Error('unexpected text_extract ' + text.slice(0, 60));
console.log('wasm ok version=' + v + ' text_len=' + text.length);
SMOKE

(cd "$TMP" && node smoke.mjs "$ROOT/corpus/cn/x06/x06-001.pdf")
echo "PASS wasm_npm_smoke"
