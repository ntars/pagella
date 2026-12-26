#!/usr/bin/env bash
# Pagella cleanroom check: ensures the project is fully self-developed.
# Exit 0 = clean, exit 1 = violation found.
set -euo pipefail

VIOLATIONS=0
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

echo "=== Pagella Cleanroom Check ==="

# 1. No GPL/AGPL source headers in code.
echo "--- 1. GPL/AGPL header check ---"
if grep -rl 'GNU General Public License\|AGPL\|GPL v2\|GPL v3' --include='*.rs' --include='*.py' --include='*.sh' --include='*.md' . 2>/dev/null | grep -v 'target/' | grep -v 'node_modules/' | grep -v 'docs/' | grep -v 'scripts/' | head -5; then
    echo "FAIL: GPL/AGPL header found"
    VIOLATIONS=$((VIOLATIONS + 1))
else
    echo "PASS: no GPL/AGPL headers"
fi

# 2. No external binary tool calls (mutool, qpdf, pdftoppm, pdftotext, veraPDF).
echo "--- 2. External binary call check ---"
if grep -rn 'Command::new("mutool")\|Command::new("qpdf")\|Command::new("pdftoppm")\|Command::new("pdftotext")\|Command::new("veraPDF")\|Command::new("mutool")' --include='*.rs' . 2>/dev/null | head -5; then
    echo "FAIL: external binary tool call found"
    VIOLATIONS=$((VIOLATIONS + 1))
else
    echo "PASS: no external binary tool calls"
fi

# 3. No Microsoft Office COM references.
echo "--- 3. Microsoft Office COM check ---"
if grep -rni 'Word\.Application\|Excel\.Application\|PowerPoint\.Application\|Microsoft 365' --include='*.rs' --include='*.py' --include='*.sh' --include='*.md' . 2>/dev/null | grep -v 'target/' | grep -v 'node_modules/' | grep -v 'docs/' | grep -v 'scripts/' | head -5; then
    echo "FAIL: Microsoft Office COM reference found"
    VIOLATIONS=$((VIOLATIONS + 1))
else
    echo "PASS: no Microsoft Office COM references"
fi

# 4. No cargo-deny advisories.
echo "--- 4. cargo-deny advisories ---"
if command -v cargo-deny >/dev/null 2>&1; then
    if CARGO_NET_OFFLINE=true cargo deny check advisories 2>&1 | grep -q 'error'; then
        echo "FAIL: cargo-deny advisories red"
        VIOLATIONS=$((VIOLATIONS + 1))
    else
        echo "PASS: cargo-deny advisories clean"
    fi
else
    echo "SKIP: cargo-deny not installed"
fi

# 5. No wasm32 compile errors (if target installed).
echo "--- 5. wasm32 compile check ---"
if rustup target list --installed 2>/dev/null | grep -q 'wasm32-unknown-unknown'; then
    if cargo check --workspace --target wasm32-unknown-unknown >/tmp/cleanroom_wasm.log 2>&1; then
        echo "PASS: wasm32 compiles"
    else
        echo "FAIL: wasm32 compile errors"
        tail -3 /tmp/cleanroom_wasm.log
        VIOLATIONS=$((VIOLATIONS + 1))
    fi
else
    echo "SKIP: wasm32 target not installed"
fi

# 6. Provenance document exists.
echo "--- 6. Provenance document ---"
if [ -f docs/provenance.md ]; then
    echo "PASS: docs/provenance.md exists"
else
    echo "FAIL: docs/provenance.md missing"
    VIOLATIONS=$((VIOLATIONS + 1))
fi

# 7. README trademark declaration.
echo "--- 7. Trademark declaration ---"
if grep -q '独立自研项目\|与任何厂商无关联\|描述性使用' README.md 2>/dev/null; then
    echo "PASS: trademark declaration present"
else
    echo "WARN: trademark declaration not found in README.md"
fi

echo "=== Summary: $VIOLATIONS violation(s) ==="
exit $VIOLATIONS
