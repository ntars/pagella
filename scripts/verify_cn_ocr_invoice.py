#!/usr/bin/env python3
"""Verifies OCR -> invoice field extraction on synthetic scanned invoices (K-07)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
CORPUS = ROOT / "corpus" / "cn" / "ocr"
GOLDEN = CORPUS / "invoice_golden.json"


def main() -> int:
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failed = 0
    for case_id, want in golden.items():
        for ext in ("png", "pdf"):
            src = CORPUS / f"{case_id}.{ext}"
            proc = subprocess.run([BIN, "invoice", "extract", str(src), "--json"], capture_output=True, text=True)
            if proc.returncode != 0:
                print(f"FAIL {case_id}.{ext}: {proc.stderr.strip()}")
                failed += 1
                continue
            got = json.loads(proc.stdout)
            mismatches = [k for k, v in want.items() if got.get(k) != v]
            if mismatches:
                print(f"FAIL {case_id}.{ext}: mismatched {mismatches}: {got}")
                failed += 1
    print(f"ocr invoice verification: {len(golden)} pages x 2 paths, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
