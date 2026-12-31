#!/usr/bin/env bash
# MB-07 fuzz 1h record: run one cargo-fuzz target for FUZZ_DURATION seconds
# (default 3600s) and log coverage/crash stats to fuzz/artifacts/<target>.log.
#
# Env: FUZZ_DURATION (default 3600), FUZZ_CORPUS (default fuzz/corpus),
#      NIGHTLY (default cargo +nightly)
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TARGET="${1:-}"
if [[ -z "$TARGET" ]]; then
  echo "usage: $0 <target_name>  (e.g. pdf_lexer pdf_page_tree pdf_content ir ...)"
  exit 2
fi

DURATION="${FUZZ_DURATION:-3600}"
CORPUS="${FUZZ_CORPUS:-$ROOT/fuzz/corpus}"
ARTIFACT_DIR="$ROOT/fuzz/artifacts"
mkdir -p "$ARTIFACT_DIR"
LOG="$ARTIFACT_DIR/${TARGET}.log"

if ! command -v cargo >/dev/null 2>&1; then
  echo "FAIL: cargo not found" >&2
  exit 2
fi

START=$(date +%s)
END=$((START + DURATION))
echo "fuzz_1h: target=$TARGET duration=${DURATION}s -> $LOG"

# Run once with max_total_time equal to the requested duration.
cargo +nightly fuzz run "$TARGET" \
  "$CORPUS" \
  -- -max_total_time=$DURATION -runs=0 -artifact_prefix=$ARTIFACT_DIR/crash_ \
  > "$LOG" 2>&1 || {
  echo "fuzz run exited non-zero; see $LOG"
}

ELAPSED=$(( $(date +%s) - START ))
echo "fuzz_1h: target=$TARGET elapsed=${ELAPSED}s log=$LOG"

# Report whether any new crash files were produced in this session.
CRASHES=$(find "$ARTIFACT_DIR" -name "crash_*" -newer "$LOG" 2>/dev/null | wc -l | tr -d ' ')
echo "crashes_new=$CRASHES"
if [[ "$CRASHES" -gt 0 ]]; then
  echo "WARNING: $CRASHES crash artifact(s) produced"
fi
