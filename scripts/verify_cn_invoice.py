#!/usr/bin/env python3
"""Verifies pagella invoice extract against corpus/cn/invoice/golden.json."""
from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
GOLDEN = ROOT / "corpus" / "cn" / "invoice" / "golden.json"


def main() -> int:
    if not Path(BIN).is_file():
        print("pagella binary not found; build with cargo build -p pagella-cli", file=sys.stderr)
        return 2
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failures = 0
    for case_id, expected in golden.items():
        path = ROOT / "corpus" / "cn" / "invoice" / f"{case_id}.xml"
        proc = subprocess.run(
            [BIN, "invoice", "extract", str(path), "--json"],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            print(f"FAIL {case_id}: exit {proc.returncode}: {proc.stderr.strip()}")
            failures += 1
            continue
        got = json.loads(proc.stdout)
        for key, value in expected.items():
            if got.get(key) != value:
                print(f"FAIL {case_id}: {key} expected {value!r} got {got.get(key)!r}")
                failures += 1
                break
        else:
            print(f"ok {case_id}")
    print(f"invoice verification: {len(golden)} cases, {failures} failures")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
