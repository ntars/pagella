#!/usr/bin/env bash
# Lightweight version manager for pagella (MB-08).
#
# Usage:
#   pagella-up.sh list-remote        list available versions (GitHub releases)
#   pagella-up.sh install <version>  download + verify + install a version
#   pagella-up.sh use <version>      switch the current version
#   pagella-up.sh current            print the current version
#   pagella-up.sh list               list installed versions
#
# Env:
#   PAGELLA_HOME           install root (default ~/.pagella)
#   PAGELLA_BASE_URL       download base URL override (http(s):// or file://)
#   PAGELLA_RELEASES_JSON  local JSON file used by list-remote (mock/testing)
set -euo pipefail

home="${PAGELLA_HOME:-$HOME/.pagella}"

detect_target() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os:$arch" in
    Linux:x86_64) echo "x86_64-unknown-linux-gnu" ;;
    Linux:aarch64|Linux:arm64) echo "aarch64-unknown-linux-gnu" ;;
    Darwin:arm64) echo "aarch64-apple-darwin" ;;
    Darwin:x86_64) echo "x86_64-apple-darwin" ;;
    MINGW*:x86_64|MSYS*:x86_64|CYGWIN*:x86_64) echo "x86_64-pc-windows-msvc" ;;
    *) echo "unsupported platform: $os $arch" >&2; exit 1 ;;
  esac
}

fetch() {
  local src="$1" dest="$2"
  case "$src" in
    file://*) cp "${src#file://}" "$dest" ;;
    http://*|https://*) curl -fsSL "$src" -o "$dest" ;;
    *) cp "$src" "$dest" ;;
  esac
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    openssl dgst -sha256 "$1" | awk '{print $NF}'
  fi
}

cmd="${1:-}"
shift || true

case "$cmd" in
  list-remote)
    if [ -n "${PAGELLA_RELEASES_JSON:-}" ]; then
      cat "$PAGELLA_RELEASES_JSON"
    else
      curl -fsSL "https://api.github.com/repos/ntars/pagella/releases"
    fi | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p'
    ;;
  install)
    ver="${1:?usage: pagella-up.sh install <version>}"
    target="$(detect_target)"
    base="${PAGELLA_BASE_URL:-https://github.com/ntars/pagella/releases/download/$ver}"
    asset="pagella-${ver}-${target}.tar.gz"
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    fetch "$base/$asset" "$tmp/$asset"
    fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS"
    expected="$(grep "  ${asset}\$" "$tmp/SHA256SUMS" | awk '{print $1}' | head -1 || true)"
    if [ -z "$expected" ]; then
      echo "missing SHA256SUMS entry for $asset" >&2
      exit 1
    fi
    actual="$(sha256_of "$tmp/$asset")"
    if [ "$expected" != "$actual" ]; then
      echo "checksum mismatch for $asset" >&2
      exit 1
    fi
    dest="$home/versions/$ver"
    mkdir -p "$dest"
    tar -xzf "$tmp/$asset" -C "$dest"
    chmod +x "$dest/pagella"
    ln -sfn "$dest" "$home/current"
    echo "installed pagella $ver -> $dest"
    ;;
  use)
    ver="${1:?usage: pagella-up.sh use <version>}"
    dest="$home/versions/$ver"
    if [ ! -x "$dest/pagella" ]; then
      echo "not installed: $ver" >&2
      exit 1
    fi
    ln -sfn "$dest" "$home/current"
    echo "now using $ver"
    ;;
  current)
    if [ -L "$home/current" ]; then
      readlink "$home/current" | sed 's#.*/##'
    else
      echo "none"
    fi
    ;;
  list)
    if [ -d "$home/versions" ]; then
      ls "$home/versions"
    fi
    ;;
  *)
    echo "usage: pagella-up.sh <list-remote|install <ver>|use <ver>|current|list>" >&2
    exit 2
    ;;
esac
