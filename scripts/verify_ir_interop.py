#!/usr/bin/env python3
"""Verifies corpus/ir-interop: every group x format converts back to matching text."""
from __future__ import annotations

import json
import os
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
DIR = ROOT / "corpus" / "ir-interop"


def main() -> int:
    golden = json.loads((DIR / "golden.json").read_text(encoding="utf-8"))
    failed = checked = 0
    with tempfile.TemporaryDirectory() as td:
        for group, want in golden.items():
            for fmt in want["formats"]:
                src = DIR / group / f"a.{fmt}"
                pdf = Path(td) / f"{group}-{fmt}.pdf"
                r = subprocess.run([BIN, "convert", str(src), "-o", str(pdf)], capture_output=True, text=True)
                if r.returncode != 0:
                    print(f"FAIL {group} {fmt}: {r.stderr.strip()}")
                    failed += 1
                    continue
                t = subprocess.run([BIN, "text", str(pdf)], capture_output=True, text=True).stdout
                if want["title"] not in t.replace("\n", ""):
                    print(f"FAIL {group} {fmt}: title missing")
                    failed += 1
                    continue
                checked += 1
    print(f"ir-interop: {checked}/{len(golden) * 4} verified, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
