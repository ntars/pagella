#!/usr/bin/env bash
# Assertion test for scripts/install.sh (R-01).
#
# Uses a file:// mock release so no network is needed:
#   1. install flow: download -> SHA-256 verify -> extract -> `pagella --version`
#   2. --verify: verifies the checksum but installs nothing
#   3. tampered SHA256SUMS (one hex digit changed) -> exit non-zero
#   4. missing SHA256SUMS entry -> exit non-zero
#   5. unknown option -> exit 2
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

FAIL=0
PASS=0
check() { # check <name> <condition-exit-code>
  local name="$1" rc="$2"
  if [[ "$rc" -eq 0 ]]; then
    echo "PASS $name"
    PASS=$((PASS + 1))
  else
    echo "FAIL $name"
    FAIL=$((FAIL + 1))
  fi
}

os="$(uname -s)"
arch="$(uname -m)"
case "$os:$arch" in
  Linux:x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux:aarch64|Linux:arm64) target="aarch64-unknown-linux-gnu" ;;
  Darwin:arm64) target="aarch64-apple-darwin" ;;
  Darwin:x86_64) target="x86_64-apple-darwin" ;;
  *) echo "unsupported platform for install test: $os $arch" >&2; exit 0 ;;
esac

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

asset="pagella-1.0.0-${target}.tar.gz"
REL="$TMP/release"
mkdir -p "$REL"
mkdir -p "$TMP/build"
cat > "$TMP/build/pagella" <<'EOF'
#!/bin/sh
echo "pagella 1.0.0"
EOF
chmod +x "$TMP/build/pagella"
tar -czf "$REL/$asset" -C "$TMP/build" pagella
echo "$(sha256_of "$REL/$asset")  $asset" > "$REL/SHA256SUMS"

# 1. install flow
BIN="$TMP/bin"
PAGELLA_BASE_URL="file://$REL" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$BIN" \
  sh scripts/install.sh >/dev/null 2>&1
rc=$?
if [[ "$rc" -eq 0 && -x "$BIN/pagella" && "$("$BIN/pagella")" == "pagella 1.0.0" ]]; then
  check "workflow-1 install script extracts and runs the mock binary" 0
else
  check "workflow-1 install script extracts and runs the mock binary" 1
fi

# 2. --verify installs nothing
BIN2="$TMP/bin2"
PAGELLA_BASE_URL="file://$REL" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$BIN2" \
  sh scripts/install.sh --verify >/dev/null 2>&1
rc=$?
if [[ "$rc" -eq 0 && ! -e "$BIN2/pagella" ]]; then
  check "workflow-2 --verify checks the checksum without installing" 0
else
  check "workflow-2 --verify checks the checksum without installing" 1
fi

# 3. tampered SHA256SUMS -> non-zero
TAMPER="$TMP/tamper"
mkdir -p "$TAMPER"
cp "$REL/$asset" "$TAMPER/$asset"
orig="$(sha256_of "$REL/$asset")"
if [[ "${orig:0:1}" == "0" ]]; then
  bad="1${orig:1}"
else
  bad="0${orig:1}"
fi
echo "$bad  $asset" > "$TAMPER/SHA256SUMS"
PAGELLA_BASE_URL="file://$TAMPER" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$TMP/bin3" \
  sh scripts/install.sh >/dev/null 2>&1
rc=$?
if [[ "$rc" -ne 0 ]]; then
  check "workflow-3 tampered SHA256SUMS is rejected (rc=$rc)" 0
else
  check "workflow-3 tampered SHA256SUMS is rejected (rc=$rc)" 1
fi

# 4. missing SHA256SUMS entry -> non-zero
MISS="$TMP/missing"
mkdir -p "$MISS"
cp "$REL/$asset" "$MISS/$asset"
echo "0000000000000000000000000000000000000000000000000000000000000000  pagella-1.0.0-other-target.tar.gz" > "$MISS/SHA256SUMS"
PAGELLA_BASE_URL="file://$MISS" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$TMP/bin4" \
  sh scripts/install.sh >/dev/null 2>&1
rc=$?
if [[ "$rc" -ne 0 ]]; then
  check "workflow-4 missing SHA256SUMS entry is rejected (rc=$rc)" 0
else
  check "workflow-4 missing SHA256SUMS entry is rejected (rc=$rc)" 1
fi

# 5. unknown option -> usage error (2)
sh scripts/install.sh --bogus >/dev/null 2>&1
rc=$?
if [[ "$rc" -eq 2 ]]; then
  check "workflow-5 unknown option exits 2" 0
else
  check "workflow-5 unknown option exits 2 (rc=$rc)" 1
fi

# 6. --verify-sig with a matching signature (openssl demo key)
if command -v openssl >/dev/null 2>&1; then
  KEY="$TMP/signing-key.pem"
  PUB="$TMP/signing-pub.pem"
  openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$KEY" >/dev/null 2>&1
  openssl pkey -in "$KEY" -pubout -out "$PUB" >/dev/null 2>&1
  SIGREL="$TMP/signed"
  mkdir -p "$SIGREL"
  cp "$REL/$asset" "$SIGREL/$asset"
  cp "$REL/SHA256SUMS" "$SIGREL/SHA256SUMS"
  if PAGELLA_SIGNING_KEY="$KEY" bash scripts/sign_artifacts.sh "$SIGREL" >/dev/null 2>&1; then
    PAGELLA_BASE_URL="file://$SIGREL" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$TMP/bin6" \
      PAGELLA_SIGNING_PUBKEY="$PUB" sh scripts/install.sh --verify-sig >/dev/null 2>&1
    rc=$?
    if [[ "$rc" -eq 0 && -x "$TMP/bin6/pagella" ]]; then
      check "workflow-6 --verify-sig accepts a valid signature" 0
    else
      check "workflow-6 --verify-sig accepts a valid signature (rc=$rc)" 1
    fi
    bash scripts/verify_artifacts.sh "$SIGREL" "$PUB" >/dev/null 2>&1
    check "workflow-7 verify_artifacts.sh accepts the signed digest" $?
    # tampered signature -> non-zero
    BADSIG="$TMP/badsig"
    mkdir -p "$BADSIG"
    cp "$SIGREL/$asset" "$SIGREL/SHA256SUMS" "$BADSIG/"
    printf 'not-a-signature' > "$BADSIG/SHA256SUMS.sig"
    PAGELLA_BASE_URL="file://$BADSIG" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$TMP/bin7" \
      PAGELLA_SIGNING_PUBKEY="$PUB" sh scripts/install.sh --verify-sig >/dev/null 2>&1
    rc=$?
    if [[ "$rc" -ne 0 ]]; then
      check "workflow-8 tampered SHA256SUMS.sig is rejected (rc=$rc)" 0
    else
      check "workflow-8 tampered SHA256SUMS.sig is rejected (rc=$rc)" 1
    fi
    # --verify-sig without a public key -> usage (2)
    PAGELLA_BASE_URL="file://$SIGREL" PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR="$TMP/bin8" \
      sh scripts/install.sh --verify-sig >/dev/null 2>&1
    rc=$?
    if [[ "$rc" -eq 2 ]]; then
      check "workflow-9 --verify-sig without PAGELLA_SIGNING_PUBKEY exits 2" 0
    else
      check "workflow-9 --verify-sig without PAGELLA_SIGNING_PUBKEY exits 2 (rc=$rc)" 1
    fi
  else
    check "workflow-6 signing with openssl" 1
  fi
fi

echo "test_install: $PASS passed, $FAIL failed"
[[ "$FAIL" -eq 0 ]]
