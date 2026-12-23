#!/usr/bin/env sh
# Pagella installer: download a single-file release binary.
#
# Usage: curl -fsSL https://github.com/ntars/pagella/releases/latest/download/install.sh | sh
# Environment overrides:
#   PAGELLA_VERSION=1.0.0-alpha.2   release tag to install
#   PAGELLA_INSTALL_DIR=/usr/local/bin  target directory (must be writable)
set -eu

repo="ntars/pagella"
version="${PAGELLA_VERSION:-latest}"
install_dir="${PAGELLA_INSTALL_DIR:-/usr/local/bin}"

os="$(uname -s)"
arch="$(uname -m)"
case "$os:$arch" in
  Linux:x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux:aarch64|Linux:arm64) target="aarch64-unknown-linux-gnu" ;;
  Darwin:arm64) target="aarch64-apple-darwin" ;;
  Darwin:x86_64) target="x86_64-apple-darwin" ;;
  MINGW*:x86_64|MSYS*:x86_64|CYGWIN*:x86_64) target="x86_64-pc-windows-msvc" ;;
  *) echo "unsupported platform: $os $arch" >&2; exit 1 ;;
esac

if [ "$version" = "latest" ]; then
  base="https://github.com/$repo/releases/latest/download"
else
  base="https://github.com/$repo/releases/download/$version"
fi

asset="pagella-$target"
if [ "$target" = "x86_64-pc-windows-msvc" ]; then
  asset="$asset.exe"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "downloading $base/$asset" >&2
curl -fsSL "$base/$asset" -o "$tmp/pagella"
if curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" 2>/dev/null; then
  (cd "$tmp" && grep "  $asset\$" SHA256SUMS | sha256sum -c - 2>/dev/null || true)
fi

mkdir -p "$install_dir" 2>/dev/null || true
if [ ! -w "$install_dir" ] && [ "$target" != "x86_64-pc-windows-msvc" ]; then
  echo "cannot write to $install_dir; set PAGELLA_INSTALL_DIR to a writable directory" >&2
  exit 1
fi
mv "$tmp/pagella" "$install_dir/pagella"
chmod +x "$install_dir/pagella" 2>/dev/null || true
echo "installed pagella to $install_dir/pagella"
