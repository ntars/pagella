#!/usr/bin/env python3
"""Verifies GB18030 text samples through `pagella text` and text->PDF->text (K-05)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
CORPUS = ROOT / "corpus" / "cn" / "encoding"
GOLDEN = CORPUS / "golden.json"


def main() -> int:
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        for case_id, want in golden.items():
            src = CORPUS / f"{case_id}.txt"
            # 1) direct text decode
            r = subprocess.run([BIN, "text", str(src)], capture_output=True, text=True)
            if r.returncode != 0 or r.stdout != want["text"]:
                print(f"FAIL {case_id} text: rc={r.returncode} {r.stderr.strip()}")
                failed += 1
                continue
            # 2) GB18030 txt -> PDF -> text extraction
            pdf = Path(tmp) / f"{case_id}.pdf"
            c = subprocess.run([BIN, "convert", str(src), "-o", str(pdf)], capture_output=True, text=True)
            if c.returncode != 0:
                print(f"FAIL {case_id} convert: {c.stderr.strip()}")
                failed += 1
                continue
            t = subprocess.run([BIN, "text", str(pdf)], capture_output=True, text=True)
            extracted = "".join(t.stdout.split())
            expected = "".join(want["text"].split())
            if t.returncode != 0 or extracted != expected:
                print(f"FAIL {case_id} pdf text: {t.stderr.strip()} extracted={extracted[:40]!r}")
                failed += 1
    print(f"cn encoding corpus: {len(golden)} samples x 2 paths, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
