#!/usr/bin/env python3
"""Toy non-document kernel: counts rows in a .toykv text container and
produces a deterministic checksum.  Used as the external-adapter example
for `pagella-oracle/report@1` (M-03).

Format of a .toykv file (one record per line):
    key=value
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path


def analyze(path: Path) -> dict:
    records = []
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if "=" in line:
            key, value = line.split("=", 1)
            records.append((key.strip(), value.strip()))
    checksum = hashlib.sha256(path.read_bytes()).hexdigest()
    return {
        "case_id": path.stem,
        "sha256": checksum,
        "metrics": {
            "row_count": float(len(records)),
            "key_count": float(len({k for k, _ in records})),
            "value_length": float(sum(len(v) for _, v in records)),
        },
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("input", help="path to a .toykv file")
    parser.add_argument("-o", "--output", help="write JSON result to file")
    args = parser.parse_args()
    result = analyze(Path(args.input))
    text = json.dumps(result, indent=2, sort_keys=True) + "\n"
    if args.output:
        Path(args.output).write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
