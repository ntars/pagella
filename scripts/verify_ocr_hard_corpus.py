#!/usr/bin/env python3
"""Verify the OCR hard corpus (MB-10): >=100 hard case PNGs + golden.json."""
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    out = ROOT / "corpus" / "cn" / "ocr-hard"
    golden_path = out / "golden.json"
    if not golden_path.is_file():
        print(f"missing {golden_path}")
        return 1
    data = json.loads(golden_path.read_text(encoding="utf-8"))
    if len(data) < 100:
        print(f"FAIL: only {len(data)} hard cases (need >= 100)")
        return 1
    for case_id in data:
        png = out / f"{case_id}.png"
        if not png.is_file():
            print(f"FAIL: missing {png}")
            return 1
    print(f"verify_ocr_hard: {len(data)}/{len(data)} cases ok (>=100 required)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
