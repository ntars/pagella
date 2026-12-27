#!/usr/bin/env python3
"""Verifies the 40 self-authored Chinese proprietary format samples (X-03)."""
from __future__ import annotations

import json
import os
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
DIR = ROOT / "corpus" / "reverse" / "cn-proprietary"


def main() -> int:
    golden = json.loads((DIR / "golden.json").read_text(encoding="utf-8"))
    failed = checked = 0
    counts: dict[str, int] = {}
    with tempfile.TemporaryDirectory() as td:
        for name, want in golden.items():
            src = DIR / name
            pdf = Path(td) / f"{name}.pdf"
            r = subprocess.run([BIN, "convert", str(src), "-o", str(pdf)], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {name} convert: {r.stderr.strip()}")
                failed += 1
                continue
            text = subprocess.run([BIN, "text", str(pdf)], capture_output=True, text=True).stdout
            flat = "".join(text.split())
            lacking = [p for p in want["paragraphs"] if "".join(p.split()) not in flat]
            if lacking:
                print(f"FAIL {name} missing: {lacking[:1]}")
                failed += 1
                continue
            counts[want["kind"]] = counts.get(want["kind"], 0) + 1
            checked += 1
    print(f"cn-proprietary: {checked}/{len(golden)} verified ({counts}), {failed} failures")
    return 1 if failed or checked != len(golden) else 0


if __name__ == "__main__":
    raise SystemExit(main())
