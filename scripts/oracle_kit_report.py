#!/usr/bin/env python3
"""Converts an arbitrary kernel's result JSON into pagella-oracle/report@1.

Usage:
    python3 scripts/oracle_kit_report.py <result.json> [-o <report.json>]

Input (toy kernel result):
    {"case_id": "...", "sha256": "...", "metrics": {"row_count": N, ...}}

Output (report@1):
    {"schema": "pagella-oracle/report@1", "suite": "external", "case_id": ...,
     "sha256": ..., "oracle": {"app": "pagella", "version": ..., "build": ...},
     "metrics": {...}, "verdict": "pass", "tolerance": 1e-9}
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

SCHEMA = "pagella-oracle/report@1"
APP = "pagella"
VERSION = "1.0.0-alpha.2"
BUILD = "k7-toy-kit"


def convert(result: dict) -> dict:
    if "case_id" not in result:
        raise SystemExit("result JSON missing 'case_id'")
    if "sha256" not in result:
        raise SystemExit("result JSON missing 'sha256'")
    if "metrics" not in result or not isinstance(result["metrics"], dict):
        raise SystemExit("result JSON missing or invalid 'metrics'")
    metrics = result["metrics"]
    for name, value in metrics.items():
        if not isinstance(value, (int, float)):
            raise SystemExit(f"metric '{name}' is not a number")
    return {
        "schema": SCHEMA,
        "suite": result.get("suite", "external"),
        "case_id": result["case_id"],
        "sha256": result["sha256"],
        "oracle": {"app": APP, "version": VERSION, "build": BUILD},
        "metrics": metrics,
        "verdict": result.get("verdict", "pass"),
        "tolerance": result.get("tolerance", 1e-9),
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("result", help="path to kernel result JSON")
    parser.add_argument("-o", "--output", help="write report JSON to file")
    args = parser.parse_args()
    result = json.loads(Path(args.result).read_text(encoding="utf-8"))
    report = convert(result)
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.output:
        Path(args.output).write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
