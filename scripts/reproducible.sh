#!/usr/bin/env bash
# Reproducible release build check (MB-07).
#
# Builds pagella-cli twice in two isolated target directories with a fixed
# --remap-path-prefix and compares the SHA-256 of the produced binary.
#
# Usage: bash scripts/reproducible.sh [--keep]
#   target dirs: ${TMPDIR:-/tmp}/pagella-repro-a and -b (kept; override with
#   PAGELLA_REPRO_ROOT=/some/dir)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BASE="${PAGELLA_REPRO_ROOT:-${TMPDIR:-/tmp}/pagella-repro}"
mkdir -p "$BASE"
A="$BASE/a"
B="$BASE/b"
rm -rf "$A" "$B"

export RUSTFLAGS="--remap-path-prefix=$ROOT=/build/pagella ${RUSTFLAGS:-}"

echo "[1/2] building in $A"
CARGO_TARGET_DIR="$A" cargo build --release --locked -p pagella-cli >/dev/null
echo "[2/2] building in $B"
CARGO_TARGET_DIR="$B" cargo build --release --locked -p pagella-cli >/dev/null

BIN_A="$A/release/pagella"
BIN_B="$B/release/pagella"
[[ -x "$BIN_A" && -x "$BIN_B" ]] || { echo "FAIL: binary not produced" >&2; exit 1; }

if command -v sha256sum >/dev/null 2>&1; then
    H1="$(sha256sum "$BIN_A" | awk '{print $1}')"
    H2="$(sha256sum "$BIN_B" | awk '{print $1}')"
else
    H1="$(shasum -a 256 "$BIN_A" | awk '{print $1}')"
    H2="$(shasum -a 256 "$BIN_B" | awk '{print $1}')"
fi
S1="$(wc -c < "$BIN_A" | tr -d ' ')"
S2="$(wc -c < "$BIN_B" | tr -d ' ')"
echo "build A: sha256=$H1 size=$S1"
echo "build B: sha256=$H2 size=$S2"

if [[ "$H1" == "$H2" ]]; then
    echo "PASS: reproducible build (identical SHA-256)"
    exit 0
fi
if cmp -s "$BIN_A" "$BIN_B"; then
    echo "PASS: reproducible build (byte-identical)"
    exit 0
fi
echo "FAIL: builds differ" >&2
cmp -l "$BIN_A" "$BIN_B" 2>/dev/null | head -5 >&2 || true
exit 1
