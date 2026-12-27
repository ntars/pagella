#!/usr/bin/env python3
"""Re-renders the 20 clreq sample pages and compares PNG SHA-256 with baseline (W-07/K-02)."""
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
SRC = ROOT / "corpus" / "cn" / "clreq"
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_clreq_baseline import samples  # noqa: E402


def main() -> int:
    baseline = json.loads(BASE.read_text(encoding="utf-8"))
    failed = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for sample_id, template, body in samples():
            md = SRC / f"{sample_id}.md"
            if not md.exists():
                md.write_text(body, encoding="utf-8")
            pdf = tmp / f"{sample_id}.pdf"
            r = subprocess.run(
                [str(BIN), "typeset", "--template", template, str(md), "-o", str(pdf)],
                capture_output=True, text=True,
            )
            if r.returncode != 0:
                print(f"FAIL {sample_id}: typeset: {r.stderr.strip()}")
                failed += 1
                continue
            pages = tmp / f"pages-{sample_id}"
            pages.mkdir()
            subprocess.run([str(BIN), "render", str(pdf), "-o", str(pages), "--dpi", "72"], capture_output=True, check=True)
            digest = hashlib.sha256((pages / "page-0001.png").read_bytes()).hexdigest()
            if digest != baseline.get(sample_id):
                print(f"FAIL {sample_id}: {digest} != {baseline.get(sample_id)}")
                failed += 1
    print(f"clreq baseline: {len(baseline)} samples, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
