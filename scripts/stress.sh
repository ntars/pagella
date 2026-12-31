#!/usr/bin/env bash
# MB-03 stress: N conversions in a loop (no failures), plus a serve fd-growth
# check (issue many /health requests and assert the server's fd count is stable).
#
# Env: STRESS_ITERS (default 1000), STRESS_SERVE_REQUESTS (default 200),
#      PAGELLA_BIN (default target/debug/pagella)
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIN="${PAGELLA_BIN:-$ROOT/target/debug/pagella}"
if [[ ! -x "$BIN" ]]; then
  echo "missing binary: $BIN (cargo build -p pagella-cli)" >&2
  exit 2
fi
N="${STRESS_ITERS:-1000}"
REQ="${STRESS_SERVE_REQUESTS:-200}"
DURATION="${STRESS_DURATION:-}"

INPUT="$(ls corpus/selfhosted/files/first/docx/公文/*.docx | head -1)"
TMP="$(mktemp -d)"
BINDIR="$(mktemp -d)"
trap 'rm -rf "$TMP" "$BINDIR"' EXIT
# Snapshot the binary so concurrent rebuilds cannot disturb a long run.
cp "$BIN" "$BINDIR/pagella"
chmod +x "$BINDIR/pagella"
BIN="$BINDIR/pagella"

FAIL=0
START=$(date +%s)
if [[ -n "$DURATION" ]]; then
  # Run for at least DURATION seconds (e.g. 1h) with a bounded iteration count.
  END=$((START + DURATION))
  I=0
  while (( $(date +%s) < END )); do
    I=$((I + 1))
    if ! "$BIN" convert "$INPUT" -o "$TMP/out.pdf" >/dev/null 2>&1; then
      FAIL=$((FAIL + 1))
    fi
  done
  ELAPSED=$(( END - START ))
  echo "convert_loop: duration=${DURATION}s, iterations=$I, $FAIL failed, ${ELAPSED}s"
else
  for i in $(seq 1 "$N"); do
    if ! "$BIN" convert "$INPUT" -o "$TMP/out.pdf" >/dev/null 2>&1; then
      FAIL=$((FAIL + 1))
    fi
  done
  ELAPSED=$(( $(date +%s) - START ))
  echo "convert_loop: $N iterations, $FAIL failed, ${ELAPSED}s"
fi
# Temp directory must only hold the last output (no accumulation).
LEFTOVER=$(find "$TMP" -type f | wc -l | tr -d ' ')
if [[ "$LEFTOVER" -gt 1 ]]; then
  echo "FAIL: temp files accumulated ($LEFTOVER files)" >&2
  FAIL=$((FAIL + 1))
fi

# serve fd check: the server's open-fd count must not grow with requests.
PORT=$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)
"$BIN" serve --port "$PORT" >/dev/null 2>&1 &
SPID=$!
READY=0
for _ in $(seq 1 100); do
  if curl -sf "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then READY=1; break; fi
  sleep 0.05
done
if [[ "$READY" -ne 1 ]]; then
  echo "FAIL: serve did not become ready" >&2
  kill "$SPID" 2>/dev/null || true
  FAIL=$((FAIL + 1))
else
  FDS_BEFORE=$(lsof -p "$SPID" 2>/dev/null | wc -l | tr -d ' ')
  REQ_FAIL=0
  for i in $(seq 1 "$REQ"); do
    curl -sf "http://127.0.0.1:$PORT/health" >/dev/null 2>&1 || REQ_FAIL=$((REQ_FAIL + 1))
  done
  FDS_AFTER=$(lsof -p "$SPID" 2>/dev/null | wc -l | tr -d ' ')
  kill "$SPID" 2>/dev/null || true
  wait "$SPID" 2>/dev/null || true
  echo "serve_requests: $REQ requests, $REQ_FAIL failed; fds before=$FDS_BEFORE after=$FDS_AFTER"
  if [[ "$REQ_FAIL" -ne 0 ]]; then FAIL=$((FAIL + 1)); fi
  if [[ $((FDS_AFTER - FDS_BEFORE)) -gt 4 ]]; then
    echo "FAIL: serve fd growth too large ($FDS_BEFORE -> $FDS_AFTER)" >&2
    FAIL=$((FAIL + 1))
  fi
fi

if [[ "$FAIL" -eq 0 ]]; then
  echo "PASS stress (no failures, no fd growth)"
  exit 0
fi
echo "FAIL stress: $FAIL failure(s)" >&2
exit 1
