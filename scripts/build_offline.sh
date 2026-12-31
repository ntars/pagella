#!/usr/bin/env bash
# Build an offline distribution tarball for pagella (MB-08):
#   <out>/pagella-<version>-<target>-offline.tar.gz
# containing bin/pagella, LICENSE, README.md, docs/, examples/.
#
# Usage: bash scripts/build_offline.sh [target]
# Env:   PAGELLA_BIN=<path>  override the binary (default target/<target>/release/pagella)
#        PAGELLA_OUT_DIR=<dir> default dist
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${PAGELLA_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
TARGET="${1:-x86_64-unknown-linux-musl}"
BIN="${PAGELLA_BIN:-target/$TARGET/release/pagella}"
OUT="${PAGELLA_OUT_DIR:-dist}"

if [[ ! -x "$BIN" ]]; then
  echo "missing binary: $BIN (run scripts/build_static.sh $TARGET or set PAGELLA_BIN)" >&2
  exit 1
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/bin"
cp "$BIN" "$stage/bin/pagella"
chmod +x "$stage/bin/pagella"
cp LICENSE "$stage/LICENSE"
cp README.md "$stage/README.md"
mkdir -p "$stage/docs" "$stage/examples"
cp docs/*.md "$stage/docs/"
cp -R examples/. "$stage/examples/" 2>/dev/null || true

mkdir -p "$OUT"
archive="$OUT/pagella-${VERSION}-${TARGET}-offline.tar.gz"
tar -czf "$archive" -C "$stage" .
echo "built $archive"
if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "$archive"
else
  shasum -a 256 "$archive"
fi
