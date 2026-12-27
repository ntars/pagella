#!/usr/bin/env python3
"""Re-renders the 8 clreq pages and compares PNG SHA-256 with the frozen baseline."""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "debug" / "pagella"
BASE = ROOT / "corpus" / "golden-render" / "clreq" / "baseline.json"
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_clreq_baseline import BODY, TEMPLATES  # noqa: E402


def main() -> int:
    baseline = json.loads(BASE.read_text(encoding="utf-8"))
    failed = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        md = tmp / "body.md"
        md.write_text(BODY, encoding="utf-8")
        for template in TEMPLATES:
            pdf = tmp / f"{template}.pdf"
            subprocess.run([str(BIN), "typeset", "--template", template, str(md), "-o", str(pdf)], capture_output=True, check=True)
            pages = tmp / f"pages-{template}"
            pages.mkdir()
            subprocess.run([str(BIN), "render", str(pdf), "-o", str(pages), "--dpi", "72"], capture_output=True, check=True)
            digest = hashlib.sha256((pages / "page-0001.png").read_bytes()).hexdigest()
            if digest != baseline.get(template):
                print(f"FAIL {template}: {digest} != {baseline.get(template)}")
                failed += 1
    print(f"clreq baseline: {len(baseline)} pages, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
