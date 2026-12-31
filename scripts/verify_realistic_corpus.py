#!/usr/bin/env python3
"""Verify the self-developed realistic corpus (MB-01).

For every case in corpus/realistic/golden.json:
  * sha256 matches the recorded hash;
  * `pagella convert <case> -o <tmp>.pdf` succeeds (exit 0);
  * the converted PDF has at least one page.

Also asserts the corpus size (>= 60 cases, >= 10 per format).

Usage: python3 scripts/verify_realistic_corpus.py [--root corpus/realistic]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGELLA = ROOT / "target" / "debug" / "pagella"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=str(ROOT / "corpus" / "realistic"))
    args = ap.parse_args()
    root = Path(args.root)
    golden_path = root / "golden.json"
    if not golden_path.is_file():
        print(f"missing {golden_path}")
        return 1
    data = json.loads(golden_path.read_text(encoding="utf-8"))
    cases = data.get("cases") or {}
    if len(cases) < 60:
        print(f"FAIL: only {len(cases)} cases (need >= 60)")
        return 1
    per_format: dict[str, int] = {}
    for name in cases:
        fmt = name.split("/", 1)[0]
        per_format[fmt] = per_format.get(fmt, 0) + 1
    for fmt, count in per_format.items():
        if count < 10:
            print(f"FAIL: format {fmt} has only {count} cases (need >= 10)")
            return 1
    if not PAGELLA.is_file():
        print(f"missing pagella binary: {PAGELLA}")
        return 2
    failed = 0
    for name, expected in cases.items():
        path = root / name
        if not path.is_file():
            print(f"FAIL {name}: missing file")
            failed += 1
            continue
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        if digest != expected.get("sha256"):
            print(f"FAIL {name}: sha256 mismatch")
            failed += 1
            continue
        with tempfile.TemporaryDirectory() as td:
            out = Path(td) / "out.pdf"
            r = subprocess.run(
                [str(PAGELLA), "convert", str(path), "-o", str(out)],
                capture_output=True,
            )
            if r.returncode != 0 or not out.is_file():
                print(f"FAIL {name}: convert rc={r.returncode} {r.stderr.decode()[:120]}")
                failed += 1
                continue
            info = subprocess.run(
                [str(PAGELLA), "info", str(out)], capture_output=True, text=True
            )
            if info.returncode != 0 or "pages=" not in info.stdout:
                print(f"FAIL {name}: info failed {info.stderr[:120]}")
                failed += 1
                continue
            pages = int(info.stdout.split("pages=")[1].split()[0])
            if pages < 1:
                print(f"FAIL {name}: no pages")
                failed += 1
    print(f"verify_realistic: {len(cases) - failed}/{len(cases)} cases ok, formats={sorted(per_format)}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
