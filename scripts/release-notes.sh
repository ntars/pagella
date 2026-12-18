#!/usr/bin/env bash
# Extract release notes for a version from CHANGELOG.md.
# Usage: scripts/release-notes.sh VERSION
# Falls back to the [Unreleased] section for pre-release versions.
set -euo pipefail

version="${1:?usage: release-notes.sh VERSION}"
changelog="${CHANGELOG:-CHANGELOG.md}"

if [[ ! -f "$changelog" ]]; then
  echo "error: $changelog not found" >&2
  exit 1
fi

if grep -q "^## \[${version}\]" "$changelog"; then
  awk -v ver="$version" '
    index($0, "## [" ver "]") == 1 { found = 1; print; next }
    found && index($0, "## [") == 1 { exit }
    found { print }
  ' "$changelog"
else
  awk '
    index($0, "## [Unreleased]") == 1 { found = 1; print; next }
    found && index($0, "## [") == 1 { exit }
    found { print }
  ' "$changelog"
fi
