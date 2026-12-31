#!/usr/bin/env bash
# Node (N-API) binding smoke test (MB-06): build the addon with cc and run
# node/smoke.js.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
cargo build -q -p pagella-capi
NODE_INC="${NODE_INC:-$(dirname "$(command -v node)")/../include/node}"
if [[ ! -f "$NODE_INC/node_api.h" ]]; then
  NODE_INC="/opt/homebrew/include/node"
fi
LIB_DIR="$(cd "$ROOT/target/debug" && pwd)"
cc -shared -undefined dynamic_lookup \
  -I "$NODE_INC" -I "$ROOT/include" \
  node/pagella.c -L "$LIB_DIR" -lpagella_capi -Wl,-rpath,"$LIB_DIR" \
  -o node/pagella.node
node node/smoke.js
echo "PASS node_smoke"
