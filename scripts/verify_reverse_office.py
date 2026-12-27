#!/usr/bin/env python3
"""Verifies the 30 self-authored binary Office samples (X-02):
each `.xls`/`.doc`/`.ppt` must convert to text matching golden and expose a
CFB stream listing through `pagella reverse inspect`.
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
DIR = ROOT / "corpus" / "reverse" / "office"


def main() -> int:
    golden = json.loads((DIR / "golden.json").read_text(encoding="utf-8"))
    failed = checked = 0
    with tempfile.TemporaryDirectory() as td:
        for kind in ("xls", "doc", "ppt"):
            for name, want in golden[kind].items():
                src = DIR / name
                pdf = Path(td) / f"{name}.pdf"
                r = subprocess.run([BIN, "convert", str(src), "-o", str(pdf)], capture_output=True, text=True)
                if r.returncode != 0:
                    print(f"FAIL {name} convert: {r.stderr.strip()}")
                    failed += 1
                    continue
                t = subprocess.run([BIN, "text", str(pdf)], capture_output=True, text=True).stdout
                flat = "".join(t.split())
                expected = "".join(want["text"].split())
                if expected not in flat:
                    print(f"FAIL {name} text mismatch: {flat[:60]!r}")
                    failed += 1
                    continue
                ins = subprocess.run([BIN, "reverse", "inspect", str(src)], capture_output=True, text=True)
                if ins.returncode != 0:
                    print(f"FAIL {name} inspect: {ins.stderr.strip()}")
                    failed += 1
                    continue
                report = json.loads(ins.stdout)
                if report.get("schema") != "pagella.reverse/v1" or report.get("kind") != "cfb":
                    print(f"FAIL {name} inspect schema: {report}")
                    failed += 1
                    continue
                checked += 1
    print(f"reverse office: {checked}/30 verified, {failed} failures")
    return 1 if failed or checked != 30 else 0


if __name__ == "__main__":
    raise SystemExit(main())
