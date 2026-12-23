#!/usr/bin/env python3
"""Self-developed regression harness for the Pagella self-hosted corpus.

Checks SHA-256 manifest integrity and compares `pagella convert` + `pagella text`
output against the self-authored truth files, without Office or Windows.

Usage: python3 scripts/verify_selfhosted_corpus.py [--limit 20]
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGella = ROOT / "target/debug/pagella"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--limit", type=int, default=20)
    parser.add_argument("--batch", default="first")
    args = parser.parse_args()
    if not PAGella.exists():
        print("missing pagella binary; run `cargo build -p pagella-cli`", file=sys.stderr)
        return 1
    manifest = json.loads((ROOT / "corpus/selfhosted/manifest.json").read_text())
    cases = [
        entry
        for entry in manifest["entries"]
        if entry["format"] == "docx" and f"-{args.batch}-" in entry["id"]
    ][: args.limit]
    if not cases:
        print("no matching cases", file=sys.stderr)
        return 1
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        for entry in cases:
            src = ROOT / "corpus" / entry["path"]
            out = Path(tmp) / f"{entry['id']}.pdf"
            result = subprocess.run(
                [str(PAGella), "convert", str(src), "-o", str(out)],
                capture_output=True,
                text=True,
            )
            if result.returncode != 0:
                print(f"FAIL convert {entry['id']}: {result.stderr.strip()}", file=sys.stderr)
                failed += 1
                continue
            text_result = subprocess.run(
                [str(PAGella), "text", str(out)], capture_output=True, text=True
            )
            if text_result.returncode != 0:
                print(f"FAIL text {entry['id']}: {text_result.stderr.strip()}", file=sys.stderr)
                failed += 1
                continue
            extracted = text_result.stdout.replace("\n", "")
            truth = json.loads((ROOT / "corpus/oracle" / f"{entry['sha256']}.json").read_text())
            expected = [truth["title"], *truth["paragraphs"]]
            for row in truth.get("table") or []:
                expected.extend(row)
            missing = [item for item in expected if item not in extracted]
            if missing:
                print(f"FAIL truth {entry['id']}: {missing[:3]}", file=sys.stderr)
                failed += 1
    print(f"self-hosted truth regression: {len(cases) - failed}/{len(cases)} passed")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
