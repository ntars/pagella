#!/usr/bin/env python3
"""Re-renders the 100 formula cases and compares PNG SHA-256 with the frozen baseline."""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "debug" / "pagella"
BASE = ROOT / "corpus" / "golden-render" / "formula" / "baseline.json"
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_formula_baseline import cases  # noqa: E402


def main() -> int:
    baseline = json.loads(BASE.read_text(encoding="utf-8"))
    failed = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for name, src in cases():
            pdf = tmp / f"{name}.pdf"
            subprocess.run([str(BIN), "math", src, "-o", str(pdf)], capture_output=True, check=True)
            pages = tmp / f"pages-{name}"
            pages.mkdir()
            subprocess.run([str(BIN), "render", str(pdf), "-o", str(pages), "--dpi", "72"], capture_output=True, check=True)
            digest = hashlib.sha256((pages / "page-0001.png").read_bytes()).hexdigest()
            if digest != baseline.get(name):
                print(f"FAIL {name}: {digest} != {baseline.get(name)}")
                failed += 1
    print(f"formula baseline: {len(baseline)} cases, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
