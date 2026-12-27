#!/usr/bin/env python3
"""Verifies pagella convert on the selfhosted EPUB corpus (chapter order)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
GOLDEN = ROOT / "corpus" / "selfhosted-epub" / "golden.json"


def main() -> int:
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        for case_id, want in golden.items():
            src = ROOT / "corpus" / "selfhosted-epub" / f"{case_id}.epub"
            out = Path(tmp) / f"{case_id}.pdf"
            proc = subprocess.run(
                [BIN, "convert", str(src), "-o", str(out)], capture_output=True, text=True
            )
            if proc.returncode != 0:
                print(f"FAIL {case_id}: convert: {proc.stderr.strip()}")
                failed += 1
                continue
            text = subprocess.run([BIN, "text", str(out)], capture_output=True, text=True).stdout
            flat = text.replace("\n", "")
            positions = [flat.find(c) for c in want["chapters"]]
            ok = flat.find(want["title"]) >= 0 and all(p >= 0 for p in positions)
            if ok and positions == sorted(positions):
                print(f"ok {case_id}")
            else:
                print(f"FAIL {case_id}: order/missing chapters {positions}")
                failed += 1
    print(f"epub verification: {len(golden)} cases, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
