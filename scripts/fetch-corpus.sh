#!/usr/bin/env bash
# Reproducible corpus fetch.
# Usage: scripts/fetch-corpus.sh [source ...]
# Sources: pdfjs poi ofdrw gutenberg (default: all)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${WORK:-$ROOT/corpus/cache}"
FILES="$ROOT/corpus/files"
MANIFEST="$ROOT/corpus/manifest.json"

sources=("$@")
if [[ ${#sources[@]} -eq 0 ]]; then
  sources=(pdfjs poi ofdrw gutenberg)
fi

run_corpus() {
  cargo run -q --manifest-path "$ROOT/Cargo.toml" -p pagella-bench --bin pagella-corpus -- "$@"
}

sparse_clone() {
  local repo="$1" dest="$2"
  if [[ ! -d "$dest/.git" ]]; then
    git clone --depth 1 --filter=blob:none --sparse "$repo" "$dest"
  fi
}

copy_matching() {
  local from="$1" to="$2" pattern="$3"
  mkdir -p "$to"
  (cd "$from" && find . -type f -name "$pattern" -print0) | while IFS= read -r -d '' rel; do
    rel="${rel#./}"
    mkdir -p "$to/$(dirname "$rel")"
    cp "$from/$rel" "$to/$rel"
  done
}

fetch_pdfjs() {
  local dest="$WORK/pdfjs" out="$FILES/pdfjs"
  sparse_clone https://github.com/mozilla/pdf.js "$dest"
  git -C "$dest" sparse-checkout set test/pdfs
  rm -rf "$out"
  copy_matching "$dest/test/pdfs" "$out" '*.pdf'
  : > "$out/SOURCES.tsv"
  (cd "$out" && find . -type f -name '*.pdf' | sort) | while read -r rel; do
    rel="${rel#./}"
    printf 'files/pdfjs/%s\thttps://github.com/mozilla/pdf.js/blob/master/test/pdfs/%s\tpdf-regression\tund\n' "$rel" "$rel" >> "$out/SOURCES.tsv"
  done
  run_corpus import --manifest "$MANIFEST" --root "$ROOT/corpus" --list "$out/SOURCES.tsv" \
    --source-id pdfjs-test-pdfs --license Apache-2.0 --redistributable false \
    --purpose "PDF parser/renderer regression" \
    --notes "pdf.js test fixture; repository is Apache-2.0 but individual fixture provenance varies; local-only."
}

fetch_poi() {
  local dest="$WORK/poi" out="$FILES/poi-docx"
  sparse_clone https://github.com/apache/poi "$dest"
  git -C "$dest" sparse-checkout set test-data/document
  rm -rf "$out"
  copy_matching "$dest/test-data/document" "$out" '*.docx'
  : > "$out/SOURCES.tsv"
  (cd "$out" && find . -type f -name '*.docx' | sort) | while read -r rel; do
    rel="${rel#./}"
    printf 'files/poi-docx/%s\thttps://github.com/apache/poi/blob/trunk/test-data/document/%s\tdocx\tund\n' "$rel" "$rel" >> "$out/SOURCES.tsv"
  done
  run_corpus import --manifest "$MANIFEST" --root "$ROOT/corpus" --list "$out/SOURCES.tsv" \
    --source-id poi-docx --license Apache-2.0 --redistributable false \
    --purpose "DOCX reader regression" \
    --notes "Apache POI test-data; repository is Apache-2.0; local-only."
}

fetch_ofdrw() {
  local dest="$WORK/ofdrw" out="$FILES/ofdrw-ofd"
  sparse_clone https://github.com/ofdrw/ofdrw "$dest"
  git -C "$dest" sparse-checkout set \
    ofdrw-archive/src/test/resources \
    ofdrw-converter/src/test/resources \
    ofdrw-converter/src/test/resources/pdf-match \
    ofdrw-crypto/src/test/resources \
    ofdrw-layout/src/test/resources \
    ofdrw-reader/src/test/resources \
    ofdrw-sign/src/test/resources \
    ofdrw-tool/src/test/resources
  rm -rf "$out"
  copy_matching "$dest" "$out" '*.ofd'
  : > "$out/SOURCES.tsv"
  (cd "$out" && find . -type f -name '*.ofd' | sort) | while read -r rel; do
    rel="${rel#./}"
    printf 'files/ofdrw-ofd/%s\thttps://github.com/ofdrw/ofdrw/blob/master/%s\tofd\tzh\n' "$rel" "$rel" >> "$out/SOURCES.tsv"
  done
  run_corpus import --manifest "$MANIFEST" --root "$ROOT/corpus" --list "$out/SOURCES.tsv" \
    --source-id ofdrw-ofd --license MIT --redistributable false \
    --purpose "OFD reader regression" \
    --notes "OFDRW test resources (MIT); local-only pending per-file provenance review."
}

fetch_gutenberg() {
  local out="$FILES/gutenberg"
  mkdir -p "$out"
  : > "$out/SOURCES.tsv"
  local ids="11 12 16 21 43 55 74 76 84 98 100 113 120 123 174 345 514 768 829 1080 1184 1232 1260 1342 1399 1400 1661 1952 2554 2600 2701 2781 2814 2821 3207 3600 4300 5200 64317 67979"
  for id in $ids; do
    local file="$out/$id.epub"
    if [[ ! -s "$file" ]]; then
      curl -sSL --max-time 90 -o "$file" "https://www.gutenberg.org/ebooks/$id.epub3.images" || true
    fi
    if [[ -s "$file" ]] && file "$file" | grep -q EPUB; then
      printf 'files/gutenberg/%s.epub\thttps://www.gutenberg.org/ebooks/%s.epub3.images\tepub\ten\n' "$id" "$id" >> "$out/SOURCES.tsv"
    else
      rm -f "$file"
      echo "gutenberg: skipped $id" >&2
    fi
  done
  run_corpus import --manifest "$MANIFEST" --root "$ROOT/corpus" --list "$out/SOURCES.tsv" \
    --source-id gutenberg-epub --license "Public Domain (US)" --redistributable false \
    --purpose "EPUB reader regression" \
    --notes "Project Gutenberg EPUB3; public-domain texts, Gutenberg terms apply; local-only."
}

mkdir -p "$WORK"
for source in "${sources[@]}"; do
  case "$source" in
    pdfjs) fetch_pdfjs ;;
    poi) fetch_poi ;;
    ofdrw) fetch_ofdrw ;;
    gutenberg) fetch_gutenberg ;;
    *) echo "unknown source: $source" >&2; exit 2 ;;
  esac
done
echo "corpus fetch complete -> $MANIFEST"
