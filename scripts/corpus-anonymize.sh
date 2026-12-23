#!/usr/bin/env bash
# Strip identifying metadata from corpus PDFs before registration.
#
# Usage: scripts/corpus-anonymize.sh <input-dir> <output-dir>
#
# For each *.pdf under <input-dir>, removes trailer /Info entries that carry
# authoring identity and drops the catalog XMP packet, writing the result to
# <output-dir> with the same relative path. DOCX/EPUB/OFD packages are copied
# unchanged and reported, because their docProps/core.xml stripping is not
# wired into `pagella edit` yet.
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <input-dir> <output-dir>" >&2
  exit 2
fi

in_dir="$1"
out_dir="$2"
if [[ ! -d "$in_dir" ]]; then
  echo "error: $in_dir not found" >&2
  exit 1
fi

if [[ -x "./target/debug/pagella" ]]; then
  PAGELIA="./target/debug/pagella"
elif [[ -x "./target/release/pagella" ]]; then
  PAGELIA="./target/release/pagella"
else
  PAGELIA="pagella"
fi

ops_file="$(mktemp -t pagella-anonymize-ops)"
trap 'rm -f "$ops_file"' EXIT
cat > "$ops_file" <<'JSON'
{"remove_info":["Author","Creator","Producer","Title","Subject","Keywords","CreationDate","ModDate"],"remove_xmp":true}
JSON

mkdir -p "$out_dir"
pdf_count=0
copied=0
while IFS= read -r -d '' file; do
  rel="${file#"$in_dir"/}"
  target="$out_dir/$rel"
  mkdir -p "$(dirname "$target")"
  lower=$(printf '%s' "$file" | tr '[:upper:]' '[:lower:]')
  case "$lower" in
    *.pdf)
      "$PAGELIA" edit "$file" --ops "$ops_file" -o "$target"
      pdf_count=$((pdf_count + 1))
      ;;
    *.docx|*.epub|*.ofd)
      cp "$file" "$target"
      echo "copied (metadata not stripped): $rel" >&2
      copied=$((copied + 1))
      ;;
  esac
done < <(find "$in_dir" -type f \( -iname '*.pdf' -o -iname '*.docx' -o -iname '*.epub' -o -iname '*.ofd' \) -print0)

echo "anonymized $pdf_count PDF(s), copied $copied package(s) -> $out_dir"
