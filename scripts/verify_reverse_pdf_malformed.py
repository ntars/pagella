#!/usr/bin/env python3
"""Verifies malformed PDF recovery (X-01): info + text extraction still work."""
from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
DIR = ROOT / "corpus" / "reverse" / "pdf-malformed"


def main() -> int:
    golden = json.loads((DIR / "golden.json").read_text(encoding="utf-8"))
    failed = checked = 0
    for name, want in golden.items():
        src = DIR / name
        info = subprocess.run([BIN, "info", str(src)], capture_output=True, text=True)
        if info.returncode != 0 or "pages=1" not in info.stdout:
            print(f"FAIL {name} info: {info.stderr.strip()} {info.stdout[:60]}")
            failed += 1
            continue
        text = subprocess.run([BIN, "text", str(src)], capture_output=True, text=True)
        if text.returncode != 0 or want["text"] not in text.stdout:
            print(f"FAIL {name} text: {text.stderr.strip()} {text.stdout[:60]!r}")
            failed += 1
            continue
        checked += 1
    print(f"malformed pdf recovery: {checked}/{len(golden)} verified, {failed} failures")
    return 1 if failed or checked != len(golden) else 0


if __name__ == "__main__":
    raise SystemExit(main())
