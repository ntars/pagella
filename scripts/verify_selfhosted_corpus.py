#!/usr/bin/env python3
"""Self-developed regression harness for the Pagella self-hosted corpus.

For each selected self-hosted document:
  * checks the manifest entry;
  * runs `pagella convert <src> -o <tmp>.pdf`;
  * runs `pagella text <tmp>.pdf`;
  * compares the extracted text with the self-authored truth file
    (`corpus/oracle/<sha256>.json`).

Supports all three formats (docx/xlsx/pptx) and all batches (first/second/third).

Usage:
  python3 scripts/verify_selfhosted_corpus.py --format docx --batch all --limit 0
  python3 scripts/verify_selfhosted_corpus.py --format all --batch first --limit 5 --json
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGELLA = ROOT / "target" / "debug" / "pagella"


def expected_items(truth: dict) -> list[str]:
    items: list[str] = []
    title = truth.get("title")
    if isinstance(title, str):
        items.append(title)
    for key in ("paragraphs", "bullets"):
        for value in truth.get(key) or []:
            items.append(str(value))
    for row in truth.get("table") or []:
        for cell in row:
            items.append(str(cell))
    for row in truth.get("rows") or []:
        for cell in row:
            items.append(str(cell))
    return items


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--format", default="docx", choices=["docx", "xlsx", "pptx", "all"])
    parser.add_argument("--batch", default="first", choices=["first", "second", "third", "all"])
    parser.add_argument(
        "--limit",
        type=int,
        default=20,
        help="max cases per format/batch; 0 means all",
    )
    parser.add_argument("--json", action="store_true", help="emit machine-readable summary")
    args = parser.parse_args()

    if not PAGELLA.exists():
        print("missing pagella binary; run `cargo build -p pagella-cli`", file=sys.stderr)
        return 1

    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    formats = ["docx", "xlsx", "pptx"] if args.format == "all" else [args.format]
    batches = ["first", "second", "third"] if args.batch == "all" else [args.batch]

    selected = []
    for fmt in formats:
        for batch in batches:
            cases = [
                e
                for e in manifest["entries"]
                if e["format"] == fmt and f"-{batch}-" in e["id"]
            ]
            if args.limit > 0:
                cases = cases[: args.limit]
            selected.extend(cases)

    if not selected:
        print("no matching cases", file=sys.stderr)
        return 1

    passed = failed = skipped = missing = 0
    failures: list[dict] = []
    with tempfile.TemporaryDirectory() as tmp:
        for entry in selected:
            src = ROOT / "corpus" / entry["path"]
            truth_path = ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json"
            if not truth_path.is_file():
                missing += 1
                failures.append({"id": entry["id"], "reason": "missing oracle truth"})
                continue
            out = Path(tmp) / f"{entry['id']}.pdf"
            result = subprocess.run(
                [str(PAGELLA), "convert", str(src), "-o", str(out)],
                capture_output=True,
                text=True,
            )
            if result.returncode != 0:
                failed += 1
                failures.append({"id": entry["id"], "reason": f"convert: {result.stderr.strip()}"})
                continue
            text_result = subprocess.run(
                [str(PAGELLA), "text", str(out)], capture_output=True, text=True
            )
            if text_result.returncode != 0:
                failed += 1
                failures.append({"id": entry["id"], "reason": f"text: {text_result.stderr.strip()}"})
                continue
            extracted = text_result.stdout.replace("\n", "")
            truth = json.loads(truth_path.read_text())
            want = expected_items(truth)
            lacking = [item for item in want if item not in extracted]
            if lacking:
                failed += 1
                failures.append({"id": entry["id"], "reason": f"truth missing: {lacking[:3]}"})
            else:
                passed += 1

    summary = {
        "total": len(selected),
        "passed": passed,
        "failed": failed,
        "missing": missing,
        "skipped": skipped,
        "format": args.format,
        "batch": args.batch,
        "limit": args.limit,
        "failures": failures[:20],
    }
    if args.json:
        print(json.dumps(summary, ensure_ascii=False, indent=2))
    else:
        for failure in failures:
            print(f"FAIL {failure['id']}: {failure['reason']}", file=sys.stderr)
        print(
            f"self-hosted truth regression: {passed}/{len(selected)} passed "
            f"(failed={failed}, missing={missing}, skipped={skipped})"
        )
    return 1 if (failed or missing) else 0


if __name__ == "__main__":
    raise SystemExit(main())
