#!/usr/bin/env python3
"""Re-renders the print RIP sample and compares SHA-256 with the frozen baseline (W-13)."""
from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_render_baseline import OUT, render_hashes  # noqa: E402


def main() -> int:
    baseline = json.loads(OUT.read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory() as td:
        hashes = render_hashes(Path(td), "gongwen-notice")
    failed = 0
    for key, want in baseline.items():
        if hashes.get(key) != want:
            print(f"FAIL {key}: {hashes.get(key)} != {want}")
            failed += 1
    print(f"print baseline: {len(baseline)} hashes, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
