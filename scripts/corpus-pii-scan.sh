#!/usr/bin/env bash
# Scan corpus files for common personal-data patterns in filenames and
# extracted text strings. Reports hits; does not modify files.
# Usage: scripts/corpus-pii-scan.sh [DIR]   (default: corpus/files)
set -euo pipefail

root="${1:-corpus/files}"
if [[ ! -d "$root" ]]; then
  echo "error: $root not found" >&2
  exit 1
fi

email_re='[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}'
cn_id_re='[1-9][0-9]{5}(19|20)[0-9]{2}(0[1-9]|1[0-2])(0[1-9]|[12][0-9]|3[01])[0-9]{3}[0-9Xx]'
phone_re='(\+?86[ -]?)?1[3-9][0-9]{9}'

hits=0
while IFS= read -r -d '' file; do
  if printf '%s' "$file" | grep -Eq "$email_re|$cn_id_re|$phone_re"; then
    echo "filename: $file"
    hits=$((hits + 1))
  fi
  # Extract printable strings and look for PII patterns (best effort).
  if strings -n 6 "$file" 2>/dev/null | grep -Eq "$email_re|$cn_id_re|$phone_re"; then
    echo "content:  $file"
    hits=$((hits + 1))
  fi
done < <(find "$root" -type f \( -name '*.pdf' -o -name '*.docx' -o -name '*.epub' -o -name '*.ofd' \) -print0)

echo "pii scan complete: $hits hit(s) under $root"
