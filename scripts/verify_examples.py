#!/usr/bin/env python3
"""Run every examples/workflows/*.sh and report pass/fail (MB-05).

Usage: python3 scripts/verify_examples.py [--min-count N]
Exit 0 when all scripts exit 0 and the count is at least --min-count (default 20).
"""
import argparse
import glob
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--min-count", type=int, default=20)
    args = ap.parse_args()
    pattern = os.path.join(ROOT, "examples", "workflows", "*.sh")
    scripts = sorted(glob.glob(pattern))
    if len(scripts) < args.min_count:
        print(f"FAIL: only {len(scripts)} example scripts (need >= {args.min_count})")
        return 1
    passed = 0
    failed = []
    for script in scripts:
        name = os.path.basename(script)
        result = subprocess.run(["bash", script], cwd=ROOT, capture_output=True, text=True)
        if result.returncode == 0:
            print(f"PASS {name}")
            passed += 1
        else:
            tail = (result.stderr or result.stdout or "").strip().splitlines()[-3:]
            print(f"FAIL {name}: " + " | ".join(tail))
            failed.append(name)
    print(f"verify_examples: {passed} passed, {len(failed)} failed, {len(scripts)} total")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
