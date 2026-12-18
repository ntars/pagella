#!/usr/bin/env bash
# Compare a Pagella page render against a reference renderer at the same DPI.
#
# Usage: scripts/pdf-diff.sh <in.pdf> <page> <dpi> [min-ssim]
#
# Reference backends (first available): mutool, pdftoppm, or macOS PDFKit
# via scripts/ref-render-pdfkit.swift (compiled once into /tmp).
set -euo pipefail

if [ "$#" -lt 3 ]; then
  echo "usage: $0 <in.pdf> <page> <dpi> [min-ssim]" >&2
  exit 2
fi

pdf="$1"
page="$2"
dpi="$3"
min_ssim="${4:-0.95}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/pagella-diff.XXXXXX")"
trap 'rm -rf "$work"' EXIT

reference="$work/reference.png"
actual="$work/page-0001.png"

if command -v mutool >/dev/null 2>&1; then
  mutool draw -q -r "$dpi" -o "$reference" "$pdf" "$page"
elif command -v pdftoppm >/dev/null 2>&1; then
  pdftoppm -f "$page" -l "$page" -r "$dpi" -png -singlefile "$pdf" "${reference%.png}"
else
  ref_bin="${TMPDIR:-/tmp}/pagella-ref-render-pdfkit"
  if [ ! -x "$ref_bin" ] || [ "$repo/scripts/ref-render-pdfkit.swift" -nt "$ref_bin" ]; then
    if ! command -v swiftc >/dev/null 2>&1; then
      echo "no reference renderer found (need mutool, pdftoppm, or swiftc)" >&2
      exit 1
    fi
    swiftc -O "$repo/scripts/ref-render-pdfkit.swift" -o "$ref_bin"
  fi
  "$ref_bin" "$pdf" "$page" "$dpi" "$reference"
fi

"$repo/target/release/pagella" render "$pdf" -o "$work/actual" --dpi "$dpi" --page "$page" >/dev/null
mv "$work/actual/page-$(printf '%04d' "$page").png" "$actual" 2>/dev/null || true
if [ ! -f "$actual" ]; then
  actual="$(find "$work/actual" -name '*.png' | head -1)"
fi
"$repo/target/release/pagella" diff "$reference" "$actual" --min-ssim "$min_ssim"
