#!/usr/bin/env bash
# Go (cgo) binding smoke test (MB-06).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
cargo build -q -p pagella-capi
(cd go && go test ./...)
echo "PASS go_smoke"
