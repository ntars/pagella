#!/usr/bin/env bash
# release_check.sh — release gate (R-02).
#
# Usage:
#   bash scripts/release_check.sh <version> [--dry-run]
#
# Checks:
#   1. version must be pure numeric/Cargo version (no leading `v`);
#   2. version equals Cargo.toml workspace version;
#   3. `pagella --version` reports the same version;
#   4. CHANGELOG has `## [<version>]` for releases, or non-empty [Unreleased]
#      for pre-releases;
#   5. `scripts/release-notes.sh <version>` extracts non-empty notes;
#   6. git tag exists, is annotated (`cat-file -t` == tag) and its commit is
#      reachable from origin/main (skipped with --dry-run).
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-}"
DRY_RUN=0
for arg in "$@"; do
    case "$arg" in
        --dry-run) DRY_RUN=1 ;;
    esac
done

if [[ -z "$VERSION" ]]; then
    echo "usage: release_check.sh <version> [--dry-run]" >&2
    exit 2
fi

FAIL=0
fail() {
    echo "FAIL: $1"
    if [[ -n "${GITHUB_ACTIONS:-}" ]]; then
        echo "::error title=release_check::$1"
    fi
    FAIL=$((FAIL + 1))
}
ok() { echo "ok: $1"; }

# 1. No leading `v`, must look like a version.
if [[ "$VERSION" == v* || "$VERSION" == V* ]]; then
    fail "version must not carry a 'v' prefix: $VERSION"
fi
if ! [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
    fail "version is not a valid semantic version: $VERSION"
fi

# 2. Equals Cargo.toml workspace version.
WORKSPACE_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
if [[ "$VERSION" != "$WORKSPACE_VERSION" ]]; then
    fail "version $VERSION does not match Cargo.toml workspace version $WORKSPACE_VERSION"
else
    ok "Cargo.toml workspace version matches $VERSION"
fi

# 3. CLI reports the same version.
BIN="${PAGELLA_BIN:-$ROOT/target/debug/pagella}"
if [[ ! -x "$BIN" ]]; then
    cargo build -q -p pagella-cli 2>/dev/null || true
fi
CLI_VERSION="$("$BIN" --version 2>/dev/null | awk '{print $2}')"
if [[ "$CLI_VERSION" != "$VERSION" ]]; then
    fail "pagella --version is $CLI_VERSION, expected $VERSION"
else
    ok "pagella --version matches $VERSION"
fi

# 4. CHANGELOG section (release) or non-empty [Unreleased] (pre-release).
if [[ "$VERSION" == *-* ]]; then
    UNRELEASED="$(awk '
        index($0, "## [Unreleased]") == 1 { found = 1; next }
        found && index($0, "## [") == 1 { exit }
        found { print }
    ' CHANGELOG.md | grep -c '[^[:space:]]' || true)"
    if [[ "$UNRELEASED" -eq 0 ]]; then
        fail "CHANGELOG [Unreleased] section is empty for pre-release $VERSION"
    else
        ok "CHANGELOG [Unreleased] non-empty ($UNRELEASED lines)"
    fi
else
    if grep -q "^## \[${VERSION}\]" CHANGELOG.md; then
        ok "CHANGELOG has section [${VERSION}]"
    else
        fail "CHANGELOG has no section [${VERSION}]"
    fi
fi

# 5. release notes extraction non-empty.
NOTES="$(bash scripts/release-notes.sh "$VERSION" 2>/dev/null | grep -c '[^[:space:]]' || true)"
if [[ "$NOTES" -eq 0 ]]; then
    fail "scripts/release-notes.sh ${VERSION} produced no notes"
else
    ok "release notes extract ${NOTES} lines"
fi

# 6. Git tag checks (skipped in dry-run).
if [[ "$DRY_RUN" -eq 1 ]]; then
    echo "skip: git tag checks (--dry-run)"
else
    TAG_TYPE="$(git cat-file -t "refs/tags/$VERSION" 2>/dev/null || true)"
    if [[ "$TAG_TYPE" == "tag" ]]; then
        ok "git tag $VERSION is an annotated tag"
        if git merge-base --is-ancestor "$VERSION^{}" origin/main 2>/dev/null; then
            ok "tag $VERSION commit is reachable from origin/main"
        else
            fail "tag $VERSION commit is not reachable from origin/main"
        fi
    else
        # Some CI checkouts flatten tag refs to the peeled commit. Fall back to
        # the remote tag listing: an annotated tag has a peeled `^{}` entry.
        REMOTE="$(git ls-remote --tags origin "refs/tags/$VERSION" "refs/tags/$VERSION^{}" 2>/dev/null || true)"
        PEELED="$(printf '%s\n' "$REMOTE" | awk -v suffix='^{}' 'index($2, suffix) {print $1}' | head -1)"
        if [[ -n "$PEELED" ]] && printf '%s\n' "$REMOTE" | grep -q "refs/tags/${VERSION}$"; then
            ok "remote tag $VERSION is an annotated tag"
            if git merge-base --is-ancestor "$PEELED" origin/main 2>/dev/null || [[ "$(git rev-parse HEAD)" == "$PEELED" ]]; then
                ok "tag $VERSION commit is reachable from origin/main"
            else
                fail "tag $VERSION commit is not reachable from origin/main"
            fi
        else
            fail "git tag $VERSION missing or not annotated (cat-file -t = '${TAG_TYPE:-missing}')"
        fi
    fi
fi

echo "=== release_check: $FAIL failure(s) ==="
exit $((FAIL > 0))
