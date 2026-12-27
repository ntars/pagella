#!/usr/bin/env bash
# Pagella goal gate: U1–U7 (read-only, exit 0/1).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
FAIL=0

echo "=== U1: Cleanroom ==="
if bash scripts/cleanroom_check.sh >/tmp/cleanroom.log 2>&1; then
    echo "PASS"
else
    echo "FAIL"; cat /tmp/cleanroom.log | tail -5; FAIL=1
fi

echo "=== U2: IR / interop ==="
if cargo test -p pagella-ir >/tmp/gg_ir.log 2>&1 && grep -q 'test result: ok' /tmp/gg_ir.log \
    && cargo run -q -p pagella-cli -- interop --matrix --json >/tmp/gg_interop.log 2>&1 \
    && cargo run -q -p pagella-cli -- bench --suite interop --json >/tmp/gg_interop_bench.log 2>&1; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U3: CN typeset ==="
if cargo test -p pagella-typeset >/tmp/gg_typeset.log 2>&1 && grep -q 'test result: ok' /tmp/gg_typeset.log \
    && cargo run -q -p pagella-cli -- bench --suite cn --json >/tmp/gg_cn_bench.log 2>&1 \
    && cargo run -q -p pagella-cli -- oracle run --suite cn --json >/tmp/gg_cn_oracle.log 2>&1; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U4: Reverse suite ==="
if cargo test -p pagella-pdf >/tmp/gg_pdf.log 2>&1 && grep -q 'test result: ok' /tmp/gg_pdf.log \
    && cargo run -q -p pagella-cli -- reverse inspect corpus/cn/caj/caj-001.caj >/tmp/gg_reverse.log 2>&1 \
    && cargo run -q -p pagella-cli -- oracle run --suite reverse --json >/tmp/gg_reverse_oracle.log 2>&1 \
    && python3 scripts/verify_reverse_pdf_malformed.py >/tmp/gg_malformed.log 2>&1; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U5: W completion ==="
if cargo test --workspace >/tmp/gg_ws.log 2>&1 && grep -q 'test result: ok' /tmp/gg_ws.log; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U6: Workflow + make ci ==="
if cargo fmt --all -- --check >/tmp/gg_fmt.log 2>&1 \
    && cargo clippy --workspace --all-targets -- -D warnings >/tmp/gg_clippy.log 2>&1 \
    && bash scripts/workflows_cn.sh >/tmp/gg_workflows.log 2>&1; then
    echo "PASS"
else
    echo "FAIL"; tail -5 /tmp/gg_workflows.log 2>/dev/null || true; FAIL=1
fi

echo "=== U7: Sensitivity gate ==="
if bash scripts/oracle_sensitivity.sh >/tmp/gg_sens.log 2>&1 \
    && cargo run -q -p pagella-oracle --example oracle-external-demo >/tmp/gg_demo.log 2>&1 \
    && bash scripts/verify_oracle_kit.sh >/tmp/gg_kit.log 2>&1; then
    echo "PASS"
else
    echo "FAIL"; tail -5 /tmp/gg_sens.log /tmp/gg_demo.log /tmp/gg_kit.log 2>/dev/null || true; FAIL=$((FAIL+1))
fi

echo "=== Result: $FAIL failure(s) ==="
exit $FAIL
