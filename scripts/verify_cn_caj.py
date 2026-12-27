#!/usr/bin/env python3
"""Verifies pagella convert on the synthetic CAJ corpus against golden."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
GOLDEN = ROOT / "corpus" / "cn" / "caj" / "golden.json"


def main() -> int:
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        for case_id, want in golden.items():
            src = ROOT / "corpus" / "cn" / "caj" / f"{case_id}.caj"
            out = Path(tmp) / f"{case_id}.pdf"
            proc = subprocess.run(
                [BIN, "convert", str(src), "-o", str(out)], capture_output=True, text=True
            )
            if proc.returncode != 0:
                print(f"FAIL {case_id}: convert: {proc.stderr.strip()}")
                failed += 1
                continue
            text = subprocess.run([BIN, "text", str(out)], capture_output=True, text=True)
            extracted = text.stdout.replace("\n", "")
            missing = [want["title"], *[line for line in want["text"].splitlines() if line]]
            lacking = [x for x in missing if x and x not in extracted]
            if text.returncode != 0 or lacking:
                print(f"FAIL {case_id}: missing {lacking[:2]}")
                failed += 1
                continue
            inspect = subprocess.run(
                [BIN, "reverse", "inspect", str(src)], capture_output=True, text=True
            )
            if inspect.returncode != 0:
                print(f"FAIL {case_id}: inspect: {inspect.stderr.strip()}")
                failed += 1
                continue
            report = json.loads(inspect.stdout)
            if (
                report.get("schema") != "pagella.reverse/v1"
                or report.get("kind") != "caj"
                or len(report.get("pages") or []) != want.get("pages")
                or report.get("metadata") != want.get("metadata")
            ):
                print(f"FAIL {case_id}: reverse inspect mismatch: {report}")
                failed += 1
                continue
            print(f"ok {case_id}")
    print(f"caj verification: {len(golden)} cases, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
