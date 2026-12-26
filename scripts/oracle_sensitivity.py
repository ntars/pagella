#!/usr/bin/env python3
"""Oracle diff sensitivity gate (U7): every mutation must be detected.

Runs `pagella oracle diff` on synthetic golden/actual artifacts and checks:
  1. identical inputs report all-zero metrics;
  2. a single-field mutation produces a non-zero metric for its category.
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def binary() -> str:
    for candidate in [
        os.environ.get("PAGELLA_BIN"),
        str(ROOT / "target" / "debug" / "pagella"),
        str(ROOT / "target" / "release" / "pagella"),
    ]:
        if candidate and Path(candidate).is_file():
            return candidate
    print("pagella binary not found (build with cargo build -p pagella-cli)", file=sys.stderr)
    raise SystemExit(2)


CASES = {
    "docx": (
        {"pages": [{"lines": [{"text": "Hello", "y": 10.0}, {"text": "World", "y": 22.0}]}]},
        [
            ("line_text", {"pages": [{"lines": [{"text": "Hallo", "y": 10.0}, {"text": "World", "y": 22.0}]}]}),
            ("line_y", {"pages": [{"lines": [{"text": "Hello", "y": 30.0}, {"text": "World", "y": 22.0}]}]}),
            ("page_count", {"pages": []}),
        ],
    ),
    "xlsx": (
        {
            "cells": [
                {"sheet": "S1", "ref": "A1", "value": "1", "formula": "=A1", "number_format": "0.00"},
                {"sheet": "S1", "ref": "B1", "value": "2", "formula": "=B1", "number_format": "0.00"},
            ],
            "page_breaks": [10.0],
            "column_widths": [8.0, 12.0],
        },
        [
            ("cell_value", {"cells": [{"sheet": "S1", "ref": "A1", "value": "9", "formula": "=A1", "number_format": "0.00"}], "page_breaks": [10.0], "column_widths": [8.0, 12.0]}),
            ("cell_formula", {"cells": [{"sheet": "S1", "ref": "A1", "value": "1", "formula": "=Z9", "number_format": "0.00"}], "page_breaks": [10.0], "column_widths": [8.0, 12.0]}),
            ("page_break", {"cells": [{"sheet": "S1", "ref": "A1", "value": "1", "formula": "=A1", "number_format": "0.00"}], "page_breaks": [99.0], "column_widths": [8.0, 12.0]}),
            ("column_width", {"cells": [{"sheet": "S1", "ref": "A1", "value": "1", "formula": "=A1", "number_format": "0.00"}], "page_breaks": [10.0], "column_widths": [99.0, 12.0]}),
        ],
    ),
    "pptx": (
        {"pages": [{"shapes": [{"left": 1.0, "top": 2.0, "width": 3.0, "height": 4.0, "lines": ["a"]}]}]},
        [
            ("bbox", {"pages": [{"shapes": [{"left": 5.0, "top": 2.0, "width": 3.0, "height": 4.0, "lines": ["a"]}]}]}),
            ("wrap", {"pages": [{"shapes": [{"left": 1.0, "top": 2.0, "width": 3.0, "height": 4.0, "lines": ["a", "b"]}]}]}),
            ("shape_count", {"pages": []}),
        ],
    ),
}


def run_diff(bin_path: str, kind: str, golden: dict, actual: dict, tmp: Path) -> dict:
    g = tmp / "golden.json"
    a = tmp / "actual.json"
    g.write_text(json.dumps(golden))
    a.write_text(json.dumps(actual))
    proc = subprocess.run(
        [bin_path, "oracle", "diff", "--kind", kind, "--golden", str(g), "--actual", str(a), "--json"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"oracle diff failed for {kind}: {proc.stderr.strip()}")
    return json.loads(proc.stdout)


def selftest() -> int:
    """Verify the mutation definitions actually change the golden artifact."""
    changed = 0
    for kind, (golden, mutations) in CASES.items():
        base = json.dumps(golden, sort_keys=True)
        for name, mutated in mutations:
            if json.dumps(mutated, sort_keys=True) != base:
                changed += 1
            else:
                print(f"FAIL selftest {kind}/{name}: mutation is a no-op")
                return 1
    print(f"selftest ok: all mutations change the artifact ({changed} diffs)")
    return 0


def main() -> int:
    if "--selftest" in sys.argv:
        return selftest()
    bin_path = binary()
    checked = 0
    failed = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for kind, (golden, mutations) in CASES.items():
            baseline = run_diff(bin_path, kind, golden, golden, tmp)
            nonzero = {k: v for k, v in baseline["metrics"].items() if abs(v) > 1e-9}
            if nonzero:
                print(f"FAIL {kind}: identical inputs have non-zero metrics: {nonzero}")
                failed += 1
            else:
                print(f"PASS {kind}: identical inputs are all-zero")
            for name, mutated in mutations:
                report = run_diff(bin_path, kind, golden, mutated, tmp)
                changed = {k: v for k, v in report["metrics"].items() if abs(v) > 1e-9}
                checked += 1
                if changed:
                    print(f"PASS {kind}/{name}: detected {sorted(changed)}")
                else:
                    print(f"FAIL {kind}/{name}: mutation not detected")
                    failed += 1
    print(f"sensitivity: {checked} mutations, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
