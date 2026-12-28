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

# Cross-linking from a non-Linux host: the host `cc` cannot link ELF objects,
# so use the `rust-lld` cross-linker that ships with the Rust toolchain.
if [[ "$(uname -s)" != "Linux" ]]; then
    HOST="$(rustc -vV | awk '/^host:/ {print $2}')"
    LLD="$(rustc --print sysroot)/lib/rustlib/$HOST/bin/rust-lld"
    if [[ -x "$LLD" ]]; then
        TARGET_ENV="$(echo "$TARGET" | tr 'a-z-' 'A-Z_')"
        export "CARGO_TARGET_${TARGET_ENV}_LINKER=$LLD"
        echo "using rust-lld cross linker: $LLD"
    fi
fi

cargo build --release -p pagella-cli --target "$TARGET"

BIN="target/$TARGET/release/pagella"
if [[ ! -x "$BIN" ]]; then
    echo "error: binary not produced at $BIN" >&2
    exit 1
fi
echo "built $BIN"

if [[ "$(uname -s)" == "Linux" ]] && command -v ldd >/dev/null 2>&1; then
    echo "--- ldd ---"
    ldd "$BIN" || true
    if ldd "$BIN" 2>/dev/null | grep -q 'libc\.so'; then
        echo "FAIL: binary still links libc dynamically" >&2
        exit 1
    fi
    echo "PASS: static (no libc dynamic dependency)"
elif command -v file >/dev/null 2>&1; then
    echo "--- file ---"
    file "$BIN"
    if file "$BIN" | grep -qE 'statically linked|static-pie linked'; then
        echo "PASS: static ELF (no dynamic interpreter)"
    else
        echo "FAIL: expected a statically linked ELF" >&2
        exit 1
    fi
fi
if [[ "$(uname -s)" == "Linux" ]]; then
    "$BIN" --version
else
    echo "note: cross-built ELF cannot execute on $(uname -s); run it on the target Linux host"
fi
