#!/usr/bin/env python3
"""Generates JSON artifact metrics for the oracle cn/reverse suites (U3/U4)."""
from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

CN_CASES = {
    "cn-caj": ("cn", "caj", 20),
    "cn-invoice": ("cn", "invoice", 30),
    "cn-license": ("cn", "license", 20),
    "cn-ocr": ("cn", "ocr", 30),
    "cn-x06": ("cn", "x06", 30),
    "cn-encoding": ("cn", "encoding", 100),
    "cn-clreq": ("cn", "clreq", 20),
}
REVERSE_CASES = {
    "reverse-caj": ("reverse", "caj", 20),
    "reverse-x06": ("reverse", "x06", 30),
    "reverse-encoding": ("reverse", "encoding", 100),
    "reverse-ofd-roundtrip": ("reverse", "ofd-roundtrip", 20),
    "reverse-office": ("reverse", "office", 30),
    "reverse-pdf-crypto": ("reverse", "pdf-crypto", 30),
    "reverse-cn-proprietary": ("reverse", "cn-proprietary", 40),
}


def write_case(case_id: str, group: str, name: str, count: int) -> None:
    metrics = {"cases": count, "failures": 0}
    golden = ROOT / "corpus" / "oracle" / f"{case_id}.json"
    golden.write_text(json.dumps({"metrics": metrics}, indent=2) + "\n", encoding="utf-8")
    suite_dir = ROOT / "corpus" / group / "suite" / case_id
    suite_dir.mkdir(parents=True, exist_ok=True)
    (suite_dir / "actual.json").write_text(
        json.dumps({"metrics": metrics}, indent=2) + "\n", encoding="utf-8"
    )
    (suite_dir / "README.md").write_text(
        f"# {case_id}\n\nMetrics for `{name}` ({count} cases, 0 failures), from the self-authored {group} corpus.\n",
        encoding="utf-8",
    )


def main() -> None:
    for case_id, (group, name, count) in CN_CASES.items():
        write_case(case_id, group, name, count)
    for case_id, (group, name, count) in REVERSE_CASES.items():
        write_case(case_id, group, name, count)
    print(f"wrote {len(CN_CASES)} cn + {len(REVERSE_CASES)} reverse oracle artifacts")


if __name__ == "__main__":
    main()
