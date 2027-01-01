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
# Scale gate (--scale) peak RSS regression threshold (MB). Tuned with
# headroom after streaming text extraction and owned-stream decoding.
DEFAULT_SCALE_MAX_RSS_MB = 300.0


def _parse_time_rss_mb(stderr_text: str) -> float | None:
    if sys.platform == "darwin":
        match = re.search(r"(\d+)\s+maximum resident set size", stderr_text)
        return int(match.group(1)) / (1024.0 * 1024.0) if match else None
    match = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", stderr_text)
    return int(match.group(1)) / 1024.0 if match else None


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
    time_bin = "/usr/bin/time"
    use_time = Path(time_bin).is_file() and os.access(time_bin, os.X_OK)
    wrapper = [time_bin, "-l" if sys.platform == "darwin" else "-v", *args] if use_time else args
    start = time.perf_counter()
    stderr_text = ""
    try:
        proc = subprocess.run(wrapper, capture_output=True, timeout=timeout)
        code = proc.returncode
        stderr_text = proc.stderr.decode("utf-8", errors="replace")
    except subprocess.TimeoutExpired:
        code = -1
    elapsed_ms = (time.perf_counter() - start) * 1000.0
    rss_mb = _parse_time_rss_mb(stderr_text) if use_time else None
    if rss_mb is None:
        # Fallback: cumulative child maxrss (KB on Linux, bytes on macOS).
        rss_kb = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        rss_mb = rss_kb / 1024.0 if sys.platform != "darwin" else rss_kb / (1024.0 * 1024.0)
    return {"name": name, "exit": code, "elapsed_ms": round(elapsed_ms, 2), "rss_mb": round(rss_mb, 2)}


def sample_pdf_scale(target_mb: int = 100) -> bytes:
    """One-page PDF with a ~target_mb content stream (scale case pdf_100mb)."""
    line = b"BT /F1 12 Tf 72 720 Td (Scale sample text line for benchmark) Tj ET\n"
    repeats = (target_mb * 1024 * 1024) // len(line)
    stream = line * repeats
    objects = [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        ),
        (4, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
        (5, b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream"),
    ]
    out = bytearray(b"%PDF-1.4\n")
    offsets = {}
    for num, body in objects:
        offsets[num] = len(out)
        out.extend(b"%d 0 obj\n" % num + body + b"\nendobj\n")
    xref = len(out)
    out.extend(b"xref\n0 6\n0000000000 65535 f \n")
    for num in range(1, 6):
        out.extend(b"%010d 00000 n \n" % offsets.get(num, 0))
    out.extend(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref)
    return bytes(out)


def build_docx(paragraphs: int) -> bytes:
    """Minimal DOCX with `paragraphs` body paragraphs (docx_2000_pages)."""
    import io
    import zipfile

    body = "".join(
        f"<w:p><w:r><w:t>Scale paragraph {i} for performance benchmark</w:t></w:r></w:p>"
        for i in range(paragraphs)
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/word/document.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
        "</Types>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
        'Target="word/document.xml"/></Relationships>'
    )
    document = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        f"<w:body>{body}</w:body></w:document>"
    )
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", content_types)
        z.writestr("_rels/.rels", rels)
        z.writestr("word/document.xml", document)
    return buf.getvalue()


def build_xlsx(rows: int) -> bytes:
    """Minimal XLSX with `rows` sheet rows (xlsx_100k_rows)."""
    import io
    import zipfile

    row_xml = "".join(
        f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>row{i}</t></is></c>'
        f'<c r="B{i}" t="inlineStr"><is><t>value{i}</t></is></c></row>'
        for i in range(1, rows + 1)
    )
    sheet = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        f"<sheetData>{row_xml}</sheetData></worksheet>"
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/xl/workbook.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        '<Override PartName="/xl/worksheets/sheet1.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        "</Types>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
        'Target="xl/workbook.xml"/></Relationships>'
    )
    workbook = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        '<sheets><sheet name="Scale" sheetId="1" r:id="rId1"/></sheets></workbook>'
    )
    wb_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" '
        'Target="worksheets/sheet1.xml"/></Relationships>'
    )
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", content_types)
        z.writestr("_rels/.rels", rels)
        z.writestr("xl/workbook.xml", workbook)
        z.writestr("xl/_rels/workbook.xml.rels", wb_rels)
        z.writestr("xl/worksheets/sheet1.xml", sheet)
    return buf.getvalue()


def build_multisheet_xlsx(sheets: int, rows_per_sheet: int) -> bytes:
    """Minimal multi-sheet XLSX (xlsx_multisheet_100k_rows).

    Sheet1 carries one 3D cross-sheet formula so the workbook exercises the
    referenced-sheet pre-scan path, while the remaining rows stay plain text.
    """
    import io
    import zipfile

    sheet_xmls = []
    for sheet_index in range(1, sheets + 1):
        rows = [
            f'<row r="1"><c r="A1"><v>1</v></c>'
            + (f'<c r="B1"><f>SUM(Sheet1:Sheet{sheets}!A1)</f><v>0</v></c>'
               if sheet_index == 1 else "")
            + "</row>"
        ]
        rows.extend(
            f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>row{i}</t></is></c>'
            f'<c r="B{i}" t="inlineStr"><is><t>value{i}</t></is></c></row>'
            for i in range(2, rows_per_sheet + 1)
        )
        sheet_xmls.append(
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            f"<sheetData>{''.join(rows)}</sheetData></worksheet>"
        )
    overrides = "".join(
        f'<Override PartName="/xl/worksheets/sheet{i}.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        for i in range(1, sheets + 1)
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/xl/workbook.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        f"{overrides}</Types>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
        'Target="xl/workbook.xml"/></Relationships>'
    )
    sheet_entries = "".join(
        f'<sheet name="Sheet{i}" sheetId="{i}" r:id="rId{i}"/>'
        for i in range(1, sheets + 1)
    )
    workbook = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        f"<sheets>{sheet_entries}</sheets></workbook>"
    )
    wb_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        + "".join(
            f'<Relationship Id="rId{i}" '
            'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" '
            f'Target="worksheets/sheet{i}.xml"/>'
            for i in range(1, sheets + 1)
        )
        + "</Relationships>"
    )
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", content_types)
        z.writestr("_rels/.rels", rels)
        z.writestr("xl/workbook.xml", workbook)
        z.writestr("xl/_rels/workbook.xml.rels", wb_rels)
        for i, sheet in enumerate(sheet_xmls, start=1):
            z.writestr(f"xl/worksheets/sheet{i}.xml", sheet)
    return buf.getvalue()


def serve_concurrent_case(pagella_bin: str, concurrency: int = 20, requests: int = 1000) -> dict:
    """Start `pagella serve` on a free port and issue `requests` /health GETs."""
    import socket
    import threading
    import urllib.request

    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    port = sock.getsockname()[1]
    sock.close()
    proc = subprocess.Popen(
        [pagella_bin, "serve", "--port", str(port)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    base = f"http://127.0.0.1:{port}/health"
    # Wait for the server to accept connections.
    ready = False
    for _ in range(100):
        try:
            urllib.request.urlopen(base, timeout=1).read()
            ready = True
            break
        except Exception:
            time.sleep(0.05)
    errors = 0
    latencies: list[float] = []

    def worker(count: int) -> None:
        nonlocal errors
        for _ in range(count):
            start = time.perf_counter()
            try:
                urllib.request.urlopen(base, timeout=5).read()
                latencies.append((time.perf_counter() - start) * 1000.0)
            except Exception:
                errors += 1

    start = time.perf_counter()
    if ready:
        per_thread = max(1, requests // concurrency)
        threads = [threading.Thread(target=worker, args=(per_thread,)) for _ in range(concurrency)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
    elapsed_ms = (time.perf_counter() - start) * 1000.0
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except Exception:
        proc.kill()
    latencies.sort()
    p95 = latencies[int((len(latencies) - 1) * 0.95)] if latencies else 0.0
    return {
        "name": "serve_concurrent_20",
        "exit": 0 if (ready and errors == 0) else 1,
        "elapsed_ms": round(elapsed_ms, 2),
        "rss_mb": 0.0,
        "requests": len(latencies),
        "errors": errors,
        "p95_ms": round(p95, 2),
    }


def run_scale(bin_path: str, args: argparse.Namespace) -> int:
    with tempfile.TemporaryDirectory() as td:
        tdir = Path(td)
        cases = []
        # pdf_100mb
        pdf = tdir / "scale-100mb.pdf"
        pdf.write_bytes(sample_pdf_scale(100))
        cases.append(run_case("pdf_100mb", [bin_path, "text", str(pdf)]))
        pdf.unlink()
        # xlsx_100k_rows
        xlsx = tdir / "scale-100k.xlsx"
        xlsx.write_bytes(build_xlsx(100_000))
        cases.append(run_case("xlsx_100k_rows", [bin_path, "convert", str(xlsx), "-o", str(tdir / "x.pdf")]))
        xlsx.unlink()
        # xlsx_multisheet_100k_rows
        multi = tdir / "scale-multisheet.xlsx"
        multi.write_bytes(build_multisheet_xlsx(4, 25_000))
        cases.append(run_case("xlsx_multisheet_100k_rows", [bin_path, "convert", str(multi), "-o", str(tdir / "m.pdf")]))
        multi.unlink()
        # docx_2000_pages
        docx = tdir / "scale-2000.docx"
        docx.write_bytes(build_docx(2000))
        cases.append(run_case("docx_2000_pages", [bin_path, "convert", str(docx), "-o", str(tdir / "d.pdf")]))
        docx.unlink()
        # ofd_500_files: convert one docx to ofd, copy to 500 files, inspect all
        ofd_dir = tdir / "ofd500"
        ofd_dir.mkdir()
        small = build_docx(4)
        small_docx = tdir / "small.docx"
        small_docx.write_bytes(small)
        subprocess.run([bin_path, "convert", str(small_docx), "-o", str(tdir / "one.ofd")],
                       capture_output=True, timeout=120)
        one_ofd = tdir / "one.ofd"
        if one_ofd.exists():
            payload = one_ofd.read_bytes()
            for i in range(500):
                (ofd_dir / f"f{i:03d}.ofd").write_bytes(payload)
            start = time.perf_counter()
            bad = 0
            for f in sorted(ofd_dir.glob("*.ofd")):
                p = subprocess.run([bin_path, "reverse", "inspect", str(f)], capture_output=True, timeout=60)
                if p.returncode != 0:
                    bad += 1
            elapsed = (time.perf_counter() - start) * 1000.0
            cases.append({"name": "ofd_500_files", "exit": 0 if bad == 0 else 1,
                          "elapsed_ms": round(elapsed, 2), "rss_mb": 0.0})
        else:
            cases.append({"name": "ofd_500_files", "exit": 1, "elapsed_ms": 0.0, "rss_mb": 0.0})
        # serve_concurrent_20
        cases.append(serve_concurrent_case(bin_path, 20, 1000))
    rss_peak = max((c.get("rss_mb", 0.0) for c in cases), default=0.0)
    cases.append({"name": "rss_peak_mb", "exit": 0, "elapsed_ms": 0.0, "rss_mb": round(rss_peak, 2)})
    failures = []
    for c in cases:
        if c["name"] == "rss_peak_mb":
            continue
        if c["exit"] != 0:
            failures.append(f"{c['name']} exit {c['exit']}")
        if c["elapsed_ms"] > args.p95_ms:
            failures.append(f"{c['name']} {c['elapsed_ms']} ms exceeds {args.p95_ms}")
    if rss_peak > args.max_rss_mb:
        failures.append(f"rss_peak_mb {rss_peak:.1f} exceeds {args.max_rss_mb}")
    report = {
        "schema": "pagella.scale/v1",
        "cases": cases,
        "p95_ms": round(max(c["elapsed_ms"] for c in cases if c["name"] != "rss_peak_mb"), 2),
        "max_rss_mb": round(rss_peak, 2),
        "failures": failures,
    }
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        for c in cases:
            print(f"{c['name']}: {c['elapsed_ms']} ms, {c['rss_mb']} MB, exit {c['exit']}")
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--p95-ms", type=float, default=DEFAULT_P95_MS)
    parser.add_argument("--max-rss-mb", type=float, default=None)
    parser.add_argument("--scale", action="store_true", help="run the MB-03 scale gate")
    args = parser.parse_args()

    if not Path(BIN).is_file():
        print("pagella binary not found", file=sys.stderr)
        return 2

    if args.scale:
        if args.max_rss_mb is None:
            args.max_rss_mb = DEFAULT_SCALE_MAX_RSS_MB
        return run_scale(BIN, args)
    if args.max_rss_mb is None:
        args.max_rss_mb = DEFAULT_MAX_RSS_MB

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
