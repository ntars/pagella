#!/usr/bin/env python3
"""Performance/memory baseline gate (W-18).

Runs a set of synthetic workloads through the pagella CLI and records wall time
and peak RSS (via /usr/bin/time -l on macOS or -v on Linux when available;
otherwise only wall time). Thresholds are configurable; a zero threshold always
fails (red probe).
"""
from __future__ import annotations

import argparse
import json
import os
import re
import resource
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))

# Defaults: p95 wall time per case (ms) and max RSS (MB).
DEFAULT_P95_MS = 60_000.0
DEFAULT_MAX_RSS_MB = 4096.0


def sample_pdf() -> bytes:
    # Build a 100-page text PDF by repeating a simple content stream.
    objects = []
    page_ids = []
    next_id = 3
    for _ in range(100):
        content_id = next_id
        page_id = next_id + 1
        next_id += 2
        page_ids.append(page_id)
        content = b"BT /F1 12 Tf 72 720 Td (Page text line for performance baseline) Tj ET"
        objects.append((content_id, b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content)))
        objects.append((page_id, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 %d 0 R >> >> /Contents %d 0 R >>" % (next_id, content_id)))
    font_id = next_id
    objects.insert(0, (1, b"<< /Type /Catalog /Pages 2 0 R >>"))
    objects.insert(1, (2, b"<< /Type /Pages /Kids [%s] /Count 100 >>" % b" ".join(b"%d 0 R" % p for p in page_ids)))
    objects.append((font_id, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"))
    out = bytearray(b"%PDF-1.4\n")
    offsets = {}
    for num, body in objects:
        offsets[num] = len(out)
        out.extend(b"%d 0 obj\n" % num + body + b"\nendobj\n")
    xref = len(out)
    out.extend(b"xref\n0 %d\n0000000000 65535 f \n" % (font_id + 1))
    for num in range(1, font_id + 1):
        out.extend(b"%010d 00000 n \n" % offsets.get(num, 0))
    out.extend(b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (font_id + 1, xref))
    return bytes(out)


def run_case(name: str, args: list[str], timeout: float = 120.0) -> dict:
    start = time.perf_counter()
    try:
        proc = subprocess.run(args, capture_output=True, timeout=timeout)
        code = proc.returncode
    except subprocess.TimeoutExpired:
        code = -1
    elapsed_ms = (time.perf_counter() - start) * 1000.0
    # maxrss of children (KB on Linux, bytes on macOS): use resource.getrusage.
    rss_kb = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    rss_mb = rss_kb / 1024.0 if sys.platform != "darwin" else rss_kb / (1024.0 * 1024.0)
    return {"name": name, "exit": code, "elapsed_ms": round(elapsed_ms, 2), "rss_mb": round(rss_mb, 2)}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--p95-ms", type=float, default=DEFAULT_P95_MS)
    parser.add_argument("--max-rss-mb", type=float, default=DEFAULT_MAX_RSS_MB)
    args = parser.parse_args()

    if not Path(BIN).is_file():
        print("pagella binary not found", file=sys.stderr)
        return 2

    with tempfile.TemporaryDirectory() as td:
        pdf = Path(td) / "big.pdf"
        pdf.write_bytes(sample_pdf())
        outdir = Path(td) / "pages"
        outdir.mkdir()
        cases = [
            run_case("text-100p", [BIN, "text", str(pdf)]),
            run_case("render-100p-p1", [BIN, "render", str(pdf), "-o", str(outdir), "--page", "1", "--dpi", "72"]),
            run_case("info-100p", [BIN, "info", str(pdf), "--json"]),
        ]
    times = sorted(c["elapsed_ms"] for c in cases)
    p95 = times[-1] if times else 0.0
    max_rss = max((c["rss_mb"] for c in cases), default=0.0)
    failures = []
    for c in cases:
        if c["exit"] != 0:
            failures.append(f"{c['name']} exit {c['exit']}")
    if p95 > args.p95_ms:
        failures.append(f"p95 {p95:.1f} ms exceeds {args.p95_ms}")
    if max_rss > args.max_rss_mb:
        failures.append(f"max RSS {max_rss:.1f} MB exceeds {args.max_rss_mb}")

    report = {"schema": "pagella.perf/v1", "cases": cases, "p95_ms": round(p95, 2), "max_rss_mb": round(max_rss, 2), "failures": failures}
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        for c in cases:
            print(f"{c['name']}: {c['elapsed_ms']} ms, {c['rss_mb']} MB, exit {c['exit']}")
        print("p95", round(p95, 2), "ms; max RSS", round(max_rss, 2), "MB")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
