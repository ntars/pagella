#!/usr/bin/env bash
# Verifies corpus manifest policy, source hashes, and oracle case records.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifest="$root/corpus/oracle/manifest.json"
bin="${PAGELLA_BIN:-$root/target/debug/pagella}"

if [[ ! -x "$bin" ]]; then
  cargo build --manifest-path "$root/Cargo.toml" -p pagella-cli --offline >/dev/null
fi

listing="$(mktemp)"
trap 'rm -f "$listing"' EXIT

python3 - "$manifest" >"$listing" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    manifest = json.load(handle)
for case in manifest.get("cases", []):
    print("\t".join([
        str(case.get("case_id", "")),
        str(case.get("sha256", "")),
        "true" if case.get("redistributable") is True else "false",
        str(case.get("source", "")),
        str(case.get("license", "")),
    ]))
PY

while IFS=$'\t' read -r case_id sha256 redistributable source license; do
  [[ -n "$case_id" ]] || continue
  if [[ -z "$license" ]]; then
    echo "missing license: $case_id" >&2
    exit 1
  fi
  if [[ "$redistributable" == "true" && "$sha256" != "auto" ]]; then
    source_path="$root/$source"
    if [[ ! -f "$source_path" ]]; then
      echo "missing corpus source: $source" >&2
      exit 1
    fi
    actual="$(shasum -a 256 "$source_path" | awk '{print $1}')"
    if [[ "$actual" != "$sha256" ]]; then
      echo "hash mismatch: $case_id expected $sha256 got $actual" >&2
      exit 1
    fi
  fi
  "$bin" oracle verify --case "$case_id" --manifest "$manifest" --json >/dev/null
  echo "ok $case_id"
done <"$listing"
