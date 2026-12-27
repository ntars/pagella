#!/usr/bin/env python3
"""Checks that every third-party crate in Cargo.lock is named in THIRD-PARTY.md."""
from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    meta = json.loads(
        subprocess.check_output(["cargo", "metadata", "--format-version", "1"], cwd=ROOT)
    )
    text = (ROOT / "THIRD-PARTY.md").read_text(encoding="utf-8")
    named = set(re.findall(r"`([A-Za-z0-9_\-]+)`", text))
    missing = sorted(
        f"{p['name']} {p['version']}"
        for p in meta["packages"]
        if p["source"] is not None and p["name"] not in named
    )
    if missing:
        print(f"FAIL: {len(missing)} dependency(ies) missing from THIRD-PARTY.md:")
        for item in missing:
            print("  " + item)
        return 1
    print(f"ok: all {sum(1 for p in meta['packages'] if p['source'] is not None)} third-party dependencies are listed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
