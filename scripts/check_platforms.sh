#!/usr/bin/env bash
# checks the cross-compile platform matrix (K-06).
# Installed rustup targets are `cargo check`ed; missing targets are reported as
# SKIP (documented blockers).
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TARGETS=(
  x86_64-unknown-linux-gnu
  aarch64-unknown-linux-gnu
  x86_64-pc-windows-msvc
  wasm32-unknown-unknown
  x86_64-unknown-linux-musl
  loongarch64-unknown-linux-gnu
  loongarch64-unknown-linux-musl
)

INSTALLED="$(rustup target list --installed 2>/dev/null || true)"
HOST="$(rustc -vV | awk '/^host:/ {print $2}')"
FAILED=0
echo "host: $HOST (macOS/arm64 host runtime is covered by cargo test --workspace)"
for target in "${TARGETS[@]}"; do
  if grep -qx "$target" <<<"$INSTALLED"; then
    if cargo check --workspace --target "$target" >/tmp/platform_check.log 2>&1; then
      echo "PASS $target"
    else
      echo "FAIL $target"
      tail -3 /tmp/platform_check.log
      FAILED=$((FAILED + 1))
    fi
  else
    echo "SKIP $target (rustup target not installed)"
  fi
done
if [ "$FAILED" -gt 0 ]; then
  echo "platform matrix: $FAILED failure(s)"
  exit 1
fi
echo "platform matrix: ok"
