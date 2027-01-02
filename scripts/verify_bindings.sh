#!/usr/bin/env bash
# verify_bindings.sh — claim-drift guard for language bindings (MB-06, 第 75 轮).
#
# docs/embedding.md declares the C ABI / Python / Go / Node / WASM npm bindings
# "已完成".  This script turns that claim into a reproducible gate:
#
#   1. static presence: every binding entry point and smoke script exists;
#   2. `--smoke` mode additionally re-runs the language-binding smokes that
#      can execute in the current environment (rustc required; cc, cargo-cdylib
#      linking, go, node, npm / wasm32 checked per binding).  A binding whose
#      toolchain is absent is reported SKIPPED with the reason, not failed.
#
# Exit codes: 0 = all present + every executable smoke passed (or was skipped
# for a recorded environment reason), 1 = missing file or smoke failure.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
FAIL=0

fail() { echo "FAIL: $1"; FAIL=$((FAIL + 1)); }
ok() { echo "ok: $1"; }
skip() { echo "skip: $1"; }

# 1. Static presence of binding entry points and smoke scripts.
FILES="include/pagella.h
crates/pagella-capi/Cargo.toml
crates/pagella-capi/src/lib.rs
python/pagella/__init__.py
go/pagella/pagella.go
node/index.js
node/pagella.c
node/smoke.js
examples/embed/capi_smoke.c
examples/wasm/pkg/package.json
examples/wasm/pkg/pagella_wasm.js
scripts/capi_smoke.sh
scripts/go_smoke.sh
scripts/node_smoke.sh
scripts/wasm_npm_smoke.sh
scripts/build_wasm.sh"
MISSING=""
for f in $FILES; do
    [[ -f "$f" ]] || MISSING="$MISSING $f"
done
if [[ -n "$MISSING" ]]; then
    fail "binding files missing:$MISSING"
else
    ok "all binding entry points and smoke scripts present"
fi

# 2. C ABI: smoke always runs when cc is available (capi is in ci already).
run_smoke() { # $1 name, $2 script
    if bash "$2" >/dev/null 2>&1; then
        ok "$1 smoke passed"
    else
        fail "$1 smoke failed (rerun: bash $2)"
    fi
}

if [[ "${1:-}" == "--smoke" ]]; then
    if command -v cc >/dev/null 2>&1 && command -v cargo >/dev/null 2>&1; then
        run_smoke "C ABI" scripts/capi_smoke.sh
    else
        skip "C ABI smoke: cc or cargo not available"
    fi

    if command -v go >/dev/null 2>&1; then
        run_smoke "Go (cgo)" scripts/go_smoke.sh
    else
        skip "Go (cgo) smoke: go not installed"
    fi

    if command -v node >/dev/null 2>&1 && command -v cc >/dev/null 2>&1; then
        run_smoke "Node (N-API)" scripts/node_smoke.sh
    else
        skip "Node (N-API) smoke: node or cc not available"
    fi

    if command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1 \
        && command -v cargo >/dev/null 2>&1; then
        run_smoke "WASM npm" scripts/wasm_npm_smoke.sh
    else
        skip "WASM npm smoke: node or npm or cargo not available"
    fi
fi

if [[ "$FAIL" -gt 0 ]]; then
    echo "verify_bindings: $FAIL check(s) failed"
    exit 1
fi
echo "verify_bindings: all checks passed"
