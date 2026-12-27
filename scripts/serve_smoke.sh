#!/usr/bin/env bash
# serve_smoke.sh — start `pagella serve` on a random localhost port, exercise
# /health, /commands, /tool and /mcp for a short run, then stop.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
BIN="${PAGELLA_BIN:-$ROOT/target/debug/pagella}"
if [[ ! -x "$BIN" ]]; then
    cargo build -q -p pagella-cli || exit 1
fi

DURATION="${SERVE_SMOKE_DURATION:-0}"
PORT=$(( (RANDOM % 20000) + 40000 ))
"$BIN" serve --port "$PORT" --token smoke-token >/tmp/pagella_serve.log 2>&1 &
SERVER_PID=$!
cleanup() { kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; }
trap cleanup EXIT

# Wait for the port.
for _ in $(seq 1 50); do
    if curl -fsS "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then break; fi
    sleep 0.1
done

FAIL=0
check() {
    local label="$1" expect="$2" actual="$3"
    if [[ "$actual" == "$expect" ]]; then
        echo "ok: $label"
    else
        echo "FAIL: $label expected $expect got $actual"
        FAIL=$((FAIL + 1))
    fi
}

health="$(curl -sS "http://127.0.0.1:$PORT/health")"
echo "$health" | grep -q '"status":"ok"' && echo "ok: /health" || { echo "FAIL: /health"; FAIL=$((FAIL+1)); }

unauth="$(curl -sS -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/commands")"
check "unauth /commands -> 401" "401" "$unauth"

commands="$(curl -sS -H 'Authorization: Bearer smoke-token' "http://127.0.0.1:$PORT/commands")"
echo "$commands" | grep -q '"commands"' && echo "ok: /commands" || { echo "FAIL: /commands"; FAIL=$((FAIL+1)); }

version="$(curl -sS -H 'Authorization: Bearer smoke-token' -X POST "http://127.0.0.1:$PORT/tool" \
    -d '{"name":"version","arguments":{}}')"
echo "$version" | grep -q '"version"' && echo "ok: /tool version" || { echo "FAIL: /tool version"; FAIL=$((FAIL+1)); }

mcp="$(curl -sS -H 'Authorization: Bearer smoke-token' -X POST "http://127.0.0.1:$PORT/mcp" \
    -d '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}')"
echo "$mcp" | grep -q '"tools"' && echo "ok: /mcp tools/list" || { echo "FAIL: /mcp tools/list"; FAIL=$((FAIL+1)); }

# Concurrency: 20 parallel /health requests.
seq 1 20 | xargs -P 10 -I{} curl -fsS "http://127.0.0.1:$PORT/health" >/dev/null 2>&1
if [[ $? -eq 0 ]]; then echo "ok: 20 concurrent /health"; else echo "FAIL: concurrent /health"; FAIL=$((FAIL+1)); fi

# Invalid JSON body -> 400.
bad="$(curl -sS -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer smoke-token' -X POST "http://127.0.0.1:$PORT/tool" -d '{not json')"
check "invalid JSON -> 400" "400" "$bad"

# Unknown endpoint -> 404.
nf="$(curl -sS -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer smoke-token' "http://127.0.0.1:$PORT/nope")"
check "unknown endpoint -> 404" "404" "$nf"

# Unknown tool -> 400.
ut="$(curl -sS -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer smoke-token' -X POST "http://127.0.0.1:$PORT/tool" -d '{"name":"nope","arguments":{}}')"
check "unknown tool -> 404" "404" "$ut"

# Optional long-run loop: repeated /health + /tool version for DURATION seconds.
if [[ "$DURATION" -gt 0 ]]; then
    END=$(( $(date +%s) + DURATION ))
    REQS=0
    while [[ $(date +%s) -lt $END ]]; do
        if ! curl -fsS "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
            echo "FAIL: long-run /health"
            FAIL=$((FAIL+1))
            break
        fi
        REQS=$((REQS+1))
    done
    echo "ok: long-run ${DURATION}s, $REQS health requests"
fi

echo "serve_smoke: $FAIL failure(s)"
exit $((FAIL > 0))
