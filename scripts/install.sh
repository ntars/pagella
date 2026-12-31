#!/usr/bin/env sh
# Pagella installer: download a release archive, verify SHA-256, install the
# single-file binary.
#
# Usage:
#   curl -fsSL https://github.com/ntars/pagella/releases/latest/download/install.sh | sh
#   sh scripts/install.sh --verify
#
# Options:
#   --verify       download and verify SHA-256 only; do not install
#   --verify-sig   also verify SHA256SUMS.sig with PAGELLA_SIGNING_PUBKEY
#
# Environment overrides:
#   PAGELLA_VERSION=1.0.0               release tag to install (default: latest)
#   PAGELLA_INSTALL_DIR=/usr/local/bin  target directory (must be writable)
#   PAGELLA_BASE_URL=...                download base URL (http(s):// or file://)
#   PAGELLA_SIGNING_PUBKEY=/path/pub.pem public key PEM for --verify-sig
set -eu

verify_only=0
verify_sig=0
for arg in "$@"; do
  case "$arg" in
    --verify) verify_only=1 ;;
    --verify-sig) verify_sig=1 ;;
    -h|--help)
      sed -n '2,17p' "$0" 2>/dev/null || true
      exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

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

if [ -n "${PAGELLA_BASE_URL:-}" ]; then
  base="${PAGELLA_BASE_URL%/}"
elif [ "$version" = "latest" ]; then
  base="https://github.com/$repo/releases/latest/download"
else
  base="https://github.com/$repo/releases/download/$version"
fi

# Resolve "latest" to a concrete tag so the archive name can be built.
if [ "$version" = "latest" ]; then
  resolved="$(curl -fsSLI -o /dev/null -w '%{url_effective}' \
    "https://github.com/$repo/releases/latest" 2>/dev/null || true)"
  case "$resolved" in
    */tag/*) version="${resolved##*/}" ;;
  esac
fi

if [ "$target" = "x86_64-pc-windows-msvc" ]; then
  asset="pagella-${version}-${target}.zip"
else
  asset="pagella-${version}-${target}.tar.gz"
fi

fetch() {
  src="$1"
  dest="$2"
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

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "downloading $base/$asset" >&2
fetch "$base/$asset" "$tmp/$asset"
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS"

if [ "$verify_sig" -eq 1 ]; then
  if [ -z "${PAGELLA_SIGNING_PUBKEY:-}" ]; then
    echo "--verify-sig requires PAGELLA_SIGNING_PUBKEY=<public key PEM>" >&2
    exit 2
  fi
  fetch "$base/SHA256SUMS.sig" "$tmp/SHA256SUMS.sig"
  if ! openssl dgst -sha256 -verify "$PAGELLA_SIGNING_PUBKEY" \
      -signature "$tmp/SHA256SUMS.sig" "$tmp/SHA256SUMS" >/dev/null 2>&1; then
    echo "signature verification failed for SHA256SUMS" >&2
    exit 1
  fi
  echo "verified SHA256SUMS signature" >&2
fi

expected="$(grep "  ${asset}\$" "$tmp/SHA256SUMS" | awk '{print $1}' | head -1 || true)"
if [ -z "$expected" ]; then
  echo "missing SHA256SUMS entry for $asset" >&2
  exit 1
fi
actual="$(sha256_of "$tmp/$asset")"
if [ "$actual" != "$expected" ]; then
  echo "checksum mismatch for $asset: expected $expected, got $actual" >&2
  exit 1
fi
echo "verified $asset (sha256 $actual)" >&2

if [ "$verify_only" -eq 1 ]; then
  exit 0
fi

mkdir -p "$tmp/extract"
case "$asset" in
  *.zip) unzip -o -q "$tmp/$asset" -d "$tmp/extract" ;;
  *) tar -xzf "$tmp/$asset" -C "$tmp/extract" ;;
esac

binary="$tmp/extract/pagella"
if [ "$target" = "x86_64-pc-windows-msvc" ]; then
  binary="$binary.exe"
fi
if [ ! -f "$binary" ]; then
  echo "archive $asset does not contain the pagella binary" >&2
  exit 1
fi

mkdir -p "$install_dir" 2>/dev/null || true
if [ ! -w "$install_dir" ] && [ "$target" != "x86_64-pc-windows-msvc" ]; then
  echo "cannot write to $install_dir; set PAGELLA_INSTALL_DIR to a writable directory" >&2
  exit 1
fi
mv "$binary" "$install_dir/pagella"
chmod +x "$install_dir/pagella" 2>/dev/null || true
echo "installed pagella to $install_dir/pagella"
