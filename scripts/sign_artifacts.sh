#!/usr/bin/env bash
# Sign a release directory's SHA256SUMS (MB-07).
#
# Usage: PAGELLA_SIGNING_KEY=/path/key.pem bash scripts/sign_artifacts.sh <dir>
# Writes <dir>/SHA256SUMS.sig (openssl dgst -sha256 -sign <key>).
set -euo pipefail
dir="${1:?usage: sign_artifacts.sh <dir>}"
key="${PAGELLA_SIGNING_KEY:?PAGELLA_SIGNING_KEY=<private key PEM> required}"
[[ -f "$dir/SHA256SUMS" ]] || { echo "missing $dir/SHA256SUMS" >&2; exit 1; }
[[ -f "$key" ]] || { echo "missing signing key: $key" >&2; exit 1; }
openssl dgst -sha256 -sign "$key" -out "$dir/SHA256SUMS.sig" "$dir/SHA256SUMS"
echo "signed $dir/SHA256SUMS -> $dir/SHA256SUMS.sig"
