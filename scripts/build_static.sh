#!/usr/bin/env bash
# Builds a fully static pagella binary (Linux musl) for 信创/Linux deployment.
#
# Usage: bash scripts/build_static.sh [target]
# Default target: x86_64-unknown-linux-musl
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TARGET="${1:-x86_64-unknown-linux-musl}"

if ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
    echo "error: rust target $TARGET is not installed; run: rustup target add $TARGET" >&2
    exit 1
fi

cargo build --release -p pagella-cli --target "$TARGET"

BIN="target/$TARGET/release/pagella"
if [[ ! -x "$BIN" ]]; then
    echo "error: binary not produced at $BIN" >&2
    exit 1
fi
echo "built $BIN"

if command -v ldd >/dev/null 2>&1; then
    echo "--- ldd ---"
    ldd "$BIN" || true
    if ldd "$BIN" 2>/dev/null | grep -q 'libc\.so'; then
        echo "FAIL: binary still links libc dynamically" >&2
        exit 1
    fi
    echo "PASS: static (no libc dynamic dependency)"
fi
"$BIN" --version
