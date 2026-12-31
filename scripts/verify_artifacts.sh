#!/usr/bin/env bash
# Verify <dir>/SHA256SUMS.sig against <dir>/SHA256SUMS with a public key (MB-07).
#
# Usage: bash scripts/verify_artifacts.sh <dir> <pubkey.pem>
set -euo pipefail
dir="${1:?usage: verify_artifacts.sh <dir> <pubkey.pem>}"
pub="${2:?usage: verify_artifacts.sh <dir> <pubkey.pem>}"
[[ -f "$dir/SHA256SUMS" && -f "$dir/SHA256SUMS.sig" ]] || {
  echo "missing SHA256SUMS or SHA256SUMS.sig in $dir" >&2
  exit 1
}
if openssl dgst -sha256 -verify "$pub" -signature "$dir/SHA256SUMS.sig" "$dir/SHA256SUMS" >/dev/null 2>&1; then
  echo "PASS: SHA256SUMS signature valid"
else
  echo "FAIL: SHA256SUMS signature invalid" >&2
  exit 1
fi
