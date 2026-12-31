#!/usr/bin/env bash
# Local lint for packaging/ + Dockerfile + docs/install.md (MB-08).
# Exits 0 when all packaging metadata matches the workspace version and formats.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
FAIL=0
fail() { echo "FAIL: $1"; FAIL=$((FAIL + 1)); }
ok() { echo "ok: $1"; }
hex64() { [[ "$1" =~ ^[0-9a-f]{64}$ ]]; }

# Homebrew formula
RB=packaging/homebrew/pagella.rb
if [[ ! -f "$RB" ]]; then
  fail "missing $RB"
else
  grep -q "class Pagella < Formula" "$RB" || fail "$RB: missing class Pagella < Formula"
  grep -q "license \"MIT\"" "$RB" || fail "$RB: license MIT missing"
  grep -q "version \"$VERSION\"" "$RB" || fail "$RB: version != $VERSION"
  grep -q "download/$VERSION/pagella-$VERSION-aarch64-apple-darwin.tar.gz" "$RB" || fail "$RB: missing aarch64-apple-darwin url"
  grep -q "download/$VERSION/pagella-$VERSION-x86_64-unknown-linux-gnu.tar.gz" "$RB" || fail "$RB: missing x86_64-linux url"
  while IFS= read -r sum; do
    hex64 "$sum" || fail "$RB: sha256 not 64-hex: $sum"
  done < <(sed -n 's/.*sha256 "\([^"]*\)".*/\1/p' "$RB")
  ok "$RB"
fi

# Scoop manifest
SCOOP=packaging/scoop/pagella.json
if [[ ! -f "$SCOOP" ]]; then
  fail "missing $SCOOP"
else
  if command -v python3 >/dev/null 2>&1; then
    python3 -c "
import json,sys
d=json.load(open('$SCOOP'))
assert d['version']=='$VERSION', d['version']
assert '$VERSION' in d['architecture']['64bit']['url']
h=d['architecture']['64bit']['hash']
assert len(h)==64 and all(c in '0123456789abcdef' for c in h), h
" || fail "$SCOOP: json/version/hash invalid"
  fi
  ok "$SCOOP"
fi

# Debian control
DEB=packaging/debian/control
[[ -f "$DEB" ]] && grep -q "^Version: $VERSION\$" "$DEB" && grep -q '^Package: pagella$' "$DEB" \
  && ok "$DEB" || fail "$DEB: Version/Package mismatch ($VERSION)"

# RPM spec
RPM=packaging/rpm/pagella.spec
[[ -f "$RPM" ]] && grep -q "^Version:.*$VERSION" "$RPM" && grep -q "^Name:.*pagella" "$RPM" \
  && grep -q "pagella-%{version}-x86_64-unknown-linux-gnu.tar.gz" "$RPM" \
  && ok "$RPM" || fail "$RPM: Version/Name/Source0 mismatch"

# AUR PKGBUILD
AUR=packaging/aur/PKGBUILD
if [[ ! -f "$AUR" ]]; then
  fail "missing $AUR"
else
  grep -q "^pkgver=$VERSION\$" "$AUR" || fail "$AUR: pkgver != $VERSION"
  grep -q 'pagella-${pkgver}-x86_64-unknown-linux-gnu.tar.gz' "$AUR" || fail "$AUR: source asset name mismatch"
  sum="$(sed -n "s/^sha256sums=('\([^']*\)').*/\1/p" "$AUR" | head -1)"
  hex64 "$sum" || fail "$AUR: sha256sums not 64-hex: $sum"
  ok "$AUR"
fi

# Dockerfile + .dockerignore
if [[ ! -f Dockerfile ]]; then
  fail "missing Dockerfile"
else
  grep -q '^FROM scratch' Dockerfile || fail "Dockerfile: expected FROM scratch"
  grep -q 'COPY target/x86_64-unknown-linux-musl/release/pagella' Dockerfile || fail "Dockerfile: missing musl binary COPY"
  grep -q '^ENTRYPOINT' Dockerfile || fail "Dockerfile: missing ENTRYPOINT"
  [[ -f .dockerignore ]] || fail "missing .dockerignore"
  ok "Dockerfile"
fi

# docs/install.md
DOC=docs/install.md
if [[ ! -f "$DOC" ]]; then
  fail "missing $DOC"
else
  for hint in Linux macOS Windows Docker 离线 信创; do
    grep -q "$hint" "$DOC" || fail "$DOC: missing section keyword '$hint'"
  done
  ok "$DOC"
fi

echo "=== lint_packaging: $FAIL failure(s) ==="
exit $((FAIL > 0))
