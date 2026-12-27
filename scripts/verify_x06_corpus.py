#!/usr/bin/env python3
"""Verifies the 30-filter synthetic corpus decodes to the expected text (X-06)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
CORPUS = ROOT / "corpus" / "cn" / "x06"
GOLDEN = CORPUS / "golden.json"


def main() -> int:
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failed = 0
    for case_id, want in golden.items():
        src = CORPUS / f"{case_id}.pdf"
        proc = subprocess.run([BIN, "text", str(src)], capture_output=True, text=True)
        if proc.returncode != 0 or want["text"] not in proc.stdout:
            print(f"FAIL {case_id} ({want['filter']}): {proc.stdout.strip()!r} {proc.stderr.strip()}")
            failed += 1
    print(f"x06 filter corpus: {len(golden)} cases, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
