#!/usr/bin/env bash
# W-21 coverage gate: wraps cargo-llvm-cov with the 80% line threshold (MB-07).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
    echo "cargo-llvm-cov not installed; run: cargo install cargo-llvm-cov --locked" >&2
    exit 2
fi
exec cargo llvm-cov --workspace --fail-under-lines 80 "$@"
