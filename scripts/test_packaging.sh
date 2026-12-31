#!/usr/bin/env bash
# MB-08 packaging assertions: packaging lint, offline tarball, pagella-up.sh
# version manager (mock release over file://), no network needed.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

FAIL=0
PASS=0
check() { # check <name> <rc>
  if [[ "$2" -eq 0 ]]; then echo "PASS $1"; PASS=$((PASS + 1)); else echo "FAIL $1"; FAIL=$((FAIL + 1)); fi
}

os="$(uname -s)"; arch="$(uname -m)"
case "$os:$arch" in
  Linux:x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux:aarch64|Linux:arm64) target="aarch64-unknown-linux-gnu" ;;
  Darwin:arm64) target="aarch64-apple-darwin" ;;
  Darwin:x86_64) target="x86_64-apple-darwin" ;;
  *) echo "unsupported platform: $os $arch" >&2; exit 0 ;;
esac

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# 1. packaging lint
bash scripts/lint_packaging.sh >/dev/null 2>&1
check "lint_packaging.sh" $?

# 2. offline tarball (use the host debug binary for the runnable check)
PAGELLA_BIN="$ROOT/target/debug/pagella" PAGELLA_OUT_DIR="$TMP/out" \
  bash scripts/build_offline.sh >/dev/null 2>&1
rc=$?
archive="$TMP/out/pagella-1.0.0-x86_64-unknown-linux-musl-offline.tar.gz"
if [[ "$rc" -eq 0 && -f "$archive" ]]; then
  mkdir -p "$TMP/unpack"
  tar -xzf "$archive" -C "$TMP/unpack"
  if [[ -x "$TMP/unpack/bin/pagella" && -f "$TMP/unpack/LICENSE" \
        && -d "$TMP/unpack/docs" && -d "$TMP/unpack/examples" \
        && "$("$TMP/unpack/bin/pagella" --version 2>/dev/null | head -1)" == "pagella 1.0.0" ]]; then
    check "offline tarball unpacks and runs (bin/pagella --version)" 0
  else
    check "offline tarball contents/run" 1
  fi
else
  check "offline tarball build (rc=$rc)" 1
fi

# 3. pagella-up list-remote (local mock JSON)
cat > "$TMP/releases.json" <<'JSON'
[
  {"tag_name": "1.0.0", "prerelease": false},
  {"tag_name": "1.0.0-rc.1", "prerelease": true}
]
JSON
out="$(PAGELLA_RELEASES_JSON="$TMP/releases.json" bash scripts/pagella-up.sh list-remote 2>/dev/null)"
if printf '%s\n' "$out" | grep -qx '1.0.0' && printf '%s\n' "$out" | grep -qx '1.0.0-rc.1'; then
  check "pagella-up list-remote lists mock versions" 0
else
  check "pagella-up list-remote lists mock versions (got: $out)" 1
fi

# 4. pagella-up install / current / use / list over a mock file:// release
REL="$TMP/rel"; mkdir -p "$REL" "$TMP/build"
printf '#!/bin/sh\necho "pagella 9.9.9"\n' > "$TMP/build/pagella"
chmod +x "$TMP/build/pagella"
tar -czf "$REL/pagella-9.9.9-${target}.tar.gz" -C "$TMP/build" pagella
h="$(shasum -a 256 "$REL/pagella-9.9.9-${target}.tar.gz" 2>/dev/null | awk '{print $1}' || true)"
if [[ -z "$h" ]] && command -v sha256sum >/dev/null 2>&1; then
  h="$(sha256sum "$REL/pagella-9.9.9-${target}.tar.gz" | awk '{print $1}')"
fi
echo "$h  pagella-9.9.9-${target}.tar.gz" > "$REL/SHA256SUMS"
HOME_DIR="$TMP/home"
PAGELLA_HOME="$HOME_DIR" PAGELLA_BASE_URL="file://$REL" \
  bash scripts/pagella-up.sh install 9.9.9 >/dev/null 2>&1
rc=$?
cur="$(PAGELLA_HOME="$HOME_DIR" bash scripts/pagella-up.sh current 2>/dev/null)"
if [[ "$rc" -eq 0 && "$cur" == "9.9.9" && "$("$HOME_DIR/current/pagella")" == "pagella 9.9.9" ]]; then
  check "pagella-up install + current" 0
else
  check "pagella-up install + current (rc=$rc cur=$cur)" 1
fi
list="$(PAGELLA_HOME="$HOME_DIR" bash scripts/pagella-up.sh list 2>/dev/null)"
if printf '%s\n' "$list" | grep -qx '9.9.9'; then
  check "pagella-up list shows installed version" 0
else
  check "pagella-up list shows installed version" 1
fi
PAGELLA_HOME="$HOME_DIR" bash scripts/pagella-up.sh use 1.0.0 >/dev/null 2>&1
rc=$?
if [[ "$rc" -ne 0 ]]; then
  check "pagella-up use of a missing version fails ($rc)" 0
else
  check "pagella-up use of a missing version fails" 1
fi

echo "test_packaging: $PASS passed, $FAIL failed"
[[ "$FAIL" -eq 0 ]]
