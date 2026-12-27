#!/usr/bin/env python3
"""Verifies self-developed template OCR on the synthetic scanned corpus (W-04/K-07).

Computes character error rate (CER) on both the image-only PDF and PNG paths;
requires CER <= 0.03 (self-defined threshold).
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import argparse
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
CORPUS = ROOT / "corpus" / "cn" / "ocr"
GOLDEN = CORPUS / "golden.json"


def cer(reference: str, hypothesis: str) -> float:
    if not reference:
        return 0.0 if not hypothesis else 1.0
    n, m = len(reference), len(hypothesis)
    prev = list(range(m + 1))
    for i in range(1, n + 1):
        cur = [i] + [0] * m
        for j in range(1, m + 1):
            cost = 0 if reference[i - 1] == hypothesis[j - 1] else 1
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + cost)
        prev = cur
    return prev[m] / n


def strip_images(text: str) -> str:
    return "\n".join(line for line in text.splitlines() if not line.strip().startswith("!["))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bulk-limit", type=int, default=50)
    args = parser.parse_args()
    golden = json.loads(GOLDEN.read_text(encoding="utf-8"))
    failed = 0
    total_ref = total_err = 0
    with tempfile.TemporaryDirectory() as tmp:
        for case_id, want in golden.items():
            ref = "".join("".join(want["lines"]).split())
            for ext in ("pdf", "png"):
                src = CORPUS / f"{case_id}.{ext}"
                out = Path(tmp) / f"{case_id}-{ext}.md"
                proc = subprocess.run(
                    [BIN, "ocr", str(src), "-o", str(out)], capture_output=True, text=True
                )
                if proc.returncode != 0:
                    print(f"FAIL {case_id}.{ext}: {proc.stderr.strip()}")
                    failed += 1
                    continue
                got = "".join(strip_images(out.read_text(encoding="utf-8")).split())
                err = round(cer(ref, got) * len(ref))
                total_ref += len(ref)
                total_err += err
                if cer(ref, got) > 0.03:
                    print(f"FAIL {case_id}.{ext}: CER {cer(ref, got):.3f}")
                    failed += 1
        # Vertical column samples (right-to-left column reading order).
        vg = json.loads((CORPUS / "golden_vertical.json").read_text(encoding="utf-8"))
        for case_id, want in vg.items():
            ref = "".join(want["columns"])
            src = CORPUS / f"{case_id}.png"
            out = Path(tmp) / f"{case_id}.md"
            proc = subprocess.run(
                [BIN, "ocr", "--vertical", str(src), "-o", str(out)], capture_output=True, text=True
            )
            if proc.returncode != 0:
                print(f"FAIL {case_id}: {proc.stderr.strip()}")
                failed += 1
                continue
            got = "".join(strip_images(out.read_text(encoding="utf-8")).split())
            err = round(cer(ref, got) * len(ref))
            total_ref += len(ref)
            total_err += err
            if cer(ref, got) > 0.03:
                print(f"FAIL {case_id}: CER {cer(ref, got):.3f} got {got}")
                failed += 1
    bulk_dir = CORPUS / "bulk"
    bulk_golden_path = bulk_dir / "golden_bulk.json"
    bulk_checked = 0
    if bulk_golden_path.exists() and args.bulk_limit != 0:
        bulk_golden = json.loads(bulk_golden_path.read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp2:
            for cid, want in list(bulk_golden.items())[: args.bulk_limit]:
                ref = "".join("".join(want["lines"]).split())
                out = Path(tmp2) / f"{cid}.md"
                proc = subprocess.run(
                    [BIN, "ocr", str(bulk_dir / f"{cid}.png"), "-o", str(out)],
                    capture_output=True,
                    text=True,
                )
                if proc.returncode != 0:
                    print(f"FAIL {cid}: {proc.stderr.strip()}")
                    failed += 1
                    continue
                got = "".join(strip_images(out.read_text(encoding="utf-8")).split())
                err = round(cer(ref, got) * len(ref))
                total_ref += len(ref)
                total_err += err
                bulk_checked += 1
                if cer(ref, got) > 0.03:
                    print(f"FAIL {cid}: CER {cer(ref, got):.3f}")
                    failed += 1
    overall = total_err / max(1, total_ref)
    print(f"ocr verification: {len(golden)} horizontal + {len(vg)} vertical + {bulk_checked} bulk pages, CER {overall:.4f}, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
