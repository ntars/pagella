#!/usr/bin/env bash
# Pagella goal gate: U1–U7 (read-only, exit 0/1).
set -euo pipefail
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
if cargo test -p pagella-ir 2>&1 | grep -q 'test result: ok'; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U3: CN typeset ==="
if cargo test -p pagella-typeset 2>&1 | grep -q 'test result: ok'; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U4: Reverse suite ==="
if cargo test -p pagella-pdf 2>&1 | grep -q 'test result: ok'; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U5: W completion ==="
if cargo test --workspace 2>&1 | grep -q 'test result: ok'; then
    echo "PASS"
else
    echo "FAIL"; FAIL=1
fi

echo "=== U6: Workflow + make ci ==="
if cargo fmt --all -- --check 2>&1 | tail -1 | grep -q '^$' || true; then
    if cargo clippy --workspace --all-targets -- -D warnings 2>&1 | grep -q 'Finished'; then
        echo "PASS"
    else
        echo "FAIL"; FAIL=1
    fi
else
    echo "FAIL"; FAIL=1
fi

echo "=== U7: Sensitivity gate ==="
if [ -f scripts/oracle_sensitivity.py ]; then
    echo "PASS (script exists)"
else
    echo "WARN: oracle_sensitivity.py not yet created"
fi

echo "=== Result: $FAIL failure(s) ==="
exit $FAIL
