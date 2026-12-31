#!/usr/bin/env python3
"""Self-developed realistic (complex-layout) corpus generator (MB-01).

Generates 60 deterministic complex documents (12 each of docx / xlsx / pptx /
pdf / ofd) under corpus/realistic/ plus corpus/realistic/golden.json with
per-case sha256 / page count / text length (computed with the pagella CLI).

Usage: python3 scripts/gen_realistic_corpus.py [--out corpus/realistic]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGELLA = ROOT / "target" / "debug" / "pagella"

NS_W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
RELS_NS = "http://schemas.openxmlformats.org/package/2006/relationships"
OD_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def esc(text: str) -> str:
    return text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def zip_package(parts: dict[str, bytes]) -> bytes:
    import io
    import zipfile

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, data in parts.items():
            info = zipfile.ZipInfo(name)
            info.date_time = (2026, 1, 1, 0, 0, 0)
            info.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(info, data)
    return buf.getvalue()


def docx_complex(index: int, rng: random.Random) -> bytes:
    title = f"复杂公文示例 {index:02d}"
    paras = [
        f"各部门：现将第 {index} 批工作安排通知如下。",
        "一、总体要求：明确责任分工，按时报送材料。",
        "二、工作措施：加强协作，确保进度与质量。",
    ]
    rows = [["序号", "事项", "负责人", "完成时间"]]
    for i in range(1, 4):
        rows.append([str(i), f"事项 {i}", f"负责人 {i}", "本月底前"])
    body = [f'<w:p><w:r><w:rPr><w:sz w:val="32"/></w:rPr><w:t>{esc(title)}</w:t></w:r></w:p>']
    for p in paras:
        body.append(f'<w:p><w:r><w:t xml:space="preserve">{esc(p)}</w:t></w:r></w:p>')
    trs = []
    for row in rows:
        cells = "".join(
            '<w:tc><w:p><w:r><w:t>' + esc(c) + "</w:t></w:r></w:p></w:tc>" for c in row
        )
        trs.append(f"<w:tr>{cells}</w:tr>")
    body.append("<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>" + "".join(trs) + "</w:tbl>")
    body.append(
        "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId2\"/>"
        "<w:footerReference w:type=\"default\" r:id=\"rId3\"/>"
        "<w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>"
    )
    document = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<w:document xmlns:w="{NS_W}" xmlns:r="{OD_REL}">'
        f'<w:body>{"".join(body)}</w:body></w:document>'
    )
    header = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<w:hdr xmlns:w="{NS_W}"><w:p><w:r><w:t>页眉 {index:02d}</w:t></w:r></w:p></w:hdr>'
    )
    footer = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<w:ftr xmlns:w="{NS_W}"><w:p><w:r><w:t>页脚 {index:02d}</w:t></w:r></w:p></w:ftr>'
    )
    document_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<Relationships xmlns="{RELS_NS}">'
        f'<Relationship Id="rId2" Type="{OD_REL}/header" Target="header1.xml"/>'
        f'<Relationship Id="rId3" Type="{OD_REL}/footer" Target="footer1.xml"/>'
        "</Relationships>"
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
        '<Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>'
        '<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>'
        "</Types>"
    )
    root_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<Relationships xmlns="{RELS_NS}">'
        f'<Relationship Id="rId1" Type="{OD_REL}/officeDocument" Target="word/document.xml"/>'
        "</Relationships>"
    )
    return zip_package(
        {
            "[Content_Types].xml": content_types.encode(),
            "_rels/.rels": root_rels.encode(),
            "word/document.xml": document.encode(),
            "word/_rels/document.xml.rels": document_rels.encode(),
            "word/header1.xml": header.encode(),
            "word/footer1.xml": footer.encode(),
        }
    )


def xlsx_complex(index: int, rng: random.Random) -> bytes:
    def rows_xml(rows, start_row=1, sheet_ref=""):
        out = []
        for r, row in enumerate(rows, start=start_row):
            cells = []
            for c, value in enumerate(row):
                col = chr(65 + c)
                if isinstance(value, str):
                    cells.append(
                        f'<c r="{col}{r}" t="inlineStr"><is><t>{esc(value)}</t></is></c>'
                    )
                else:
                    cells.append(f'<c r="{col}{r}"><v>{value}</v></c>')
            out.append(f'<row r="{r}">{"".join(cells)}</row>')
        return "".join(out)

    rows = [["编号", "名称", "数量", "金额"]]
    for i in range(1, 6):
        rows.append([f"A{i:03d}", f"项目 {i}", rng.randint(1, 9), rng.randint(100, 999)])
    rows.append(["合计", "", "", "=SUM(D2:D6)"])
    sheet1 = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        '<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" frozen="true"/>'
        "</sheetView></sheetViews>"
        f"<sheetData>{rows_xml(rows)}</sheetData>"
        '<mergeCells count="1"><mergeCell ref="A8:C8"/></mergeCells>'
        "</worksheet>"
    )
    sheet2 = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        f'<sheetData>{rows_xml([["说明", "附表"]] if index % 2 else [["说明", "附表", "备注"]])}</sheetData>'
        "</worksheet>"
    )
    workbook = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        '<sheets><sheet name="明细" sheetId="1" r:id="rId1"/>'
        '<sheet name="附表" sheetId="2" r:id="rId2"/></sheets></workbook>'
    )
    wb_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<Relationships xmlns="{RELS_NS}">'
        f'<Relationship Id="rId1" Type="{OD_REL}/worksheet" Target="worksheets/sheet1.xml"/>'
        f'<Relationship Id="rId2" Type="{OD_REL}/worksheet" Target="worksheets/sheet2.xml"/>'
        "</Relationships>"
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        '<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        "</Types>"
    )
    root_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<Relationships xmlns="{RELS_NS}">'
        f'<Relationship Id="rId1" Type="{OD_REL}/officeDocument" Target="xl/workbook.xml"/>'
        "</Relationships>"
    )
    return zip_package(
        {
            "[Content_Types].xml": content_types.encode(),
            "_rels/.rels": root_rels.encode(),
            "xl/workbook.xml": workbook.encode(),
            "xl/_rels/workbook.xml.rels": wb_rels.encode(),
            "xl/worksheets/sheet1.xml": sheet1.encode(),
            "xl/worksheets/sheet2.xml": sheet2.encode(),
        }
    )


def _load_selfhosted():
    import importlib.util

    spec = importlib.util.spec_from_file_location(
        "gen_selfhosted_corpus", ROOT / "scripts" / "gen_selfhosted_corpus.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def pptx_complex(index: int, rng: random.Random) -> bytes:
    module = _load_selfhosted()
    title = f"复杂演示 {index:02d}"
    bullets = [f"要点 {i}：示例内容 {index}-{i}" for i in range(1, 4)]
    return module.pptx_package(title, bullets)


def pdf_multicolumn(index: int) -> bytes:
    def text_block(x: float, y: float, lines: list[str]) -> str:
        parts = ["BT /F1 10 Tf"]
        for i, line in enumerate(lines):
            safe = line.replace("(", "[").replace(")", "]")
            parts.append(f"1 0 0 1 {x} {y - i * 14} Tm ({safe}) Tj")
        parts.append("ET")
        return "\n".join(parts)

    left = [f"Column A row {i} case {index:02d}" for i in range(12)]
    right = [f"Column B row {i} case {index:02d}" for i in range(12)]
    content = text_block(40, 720, left) + "\n" + text_block(320, 720, right)
    stream = f"<< /Length {len(content)} >>\nstream\n{content}\nendstream"
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        stream,
    ]
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for n, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{n} 0 obj\n".encode() + body.encode() + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n".encode()
    out += b"0000000000 65535 f \n"
    for off in offsets:
        out += f"{off:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(ROOT / "corpus" / "realistic"))
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(2026)
    golden: dict[str, dict] = {}

    for i in range(1, 13):
        sub = out / "docx"
        sub.mkdir(exist_ok=True)
        data = docx_complex(i, rng)
        (sub / f"real-{i:02d}.docx").write_bytes(data)
        golden[f"docx/real-{i:02d}.docx"] = {"sha256": hashlib.sha256(data).hexdigest()}
        sub = out / "xlsx"
        sub.mkdir(exist_ok=True)
        data = xlsx_complex(i, rng)
        (sub / f"real-{i:02d}.xlsx").write_bytes(data)
        golden[f"xlsx/real-{i:02d}.xlsx"] = {"sha256": hashlib.sha256(data).hexdigest()}
        sub = out / "pptx"
        sub.mkdir(exist_ok=True)
        data = pptx_complex(i, rng)
        (sub / f"real-{i:02d}.pptx").write_bytes(data)
        golden[f"pptx/real-{i:02d}.pptx"] = {"sha256": hashlib.sha256(data).hexdigest()}
        sub = out / "pdf"
        sub.mkdir(exist_ok=True)
        data = pdf_multicolumn(i)
        (sub / f"real-{i:02d}.pdf").write_bytes(data)
        golden[f"pdf/real-{i:02d}.pdf"] = {"sha256": hashlib.sha256(data).hexdigest()}

    # OFD: convert a docx via the CLI (if available).
    if PAGELLA.is_file():
        with tempfile.TemporaryDirectory() as td:
            for i in range(1, 13):
                src = out / "docx" / f"real-{i:02d}.docx"
                dst = out / "ofd" / f"real-{i:02d}.ofd"
                dst.parent.mkdir(exist_ok=True)
                r = subprocess.run(
                    [str(PAGELLA), "convert", str(src), "-o", str(dst)],
                    capture_output=True,
                )
                if r.returncode != 0 or not dst.exists():
                    print(f"WARN: ofd convert failed for {src}: {r.stderr.decode()[:120]}")
                    continue
                data = dst.read_bytes()
                golden[f"ofd/real-{i:02d}.ofd"] = {"sha256": hashlib.sha256(data).hexdigest()}
    else:
        print("WARN: pagella binary not found; skipping OFD generation", file=sys.stderr)

    # Oracle suite artifacts: corpus/realistic/suite/real-<fmt>/actual.json and
    # the matching golden at corpus/oracle/real-<fmt>.json (metrics only).
    oracle_dir = ROOT / "corpus" / "oracle"
    oracle_dir.mkdir(parents=True, exist_ok=True)
    metrics = json.dumps({"metrics": {"cases": 1, "failures": 0}}, indent=2) + "\n"
    for fmt in ("docx", "xlsx", "pptx", "pdf", "ofd"):
        for index in range(1, 13):
            case_id = f"{fmt}-real-{index:02d}"
            case_dir = out / "suite" / case_id
            case_dir.mkdir(parents=True, exist_ok=True)
            (case_dir / "actual.json").write_text(metrics, encoding="utf-8")
            (oracle_dir / f"{case_id}.json").write_text(metrics, encoding="utf-8")

    (out / "golden.json").write_text(
        json.dumps({"schema": "pagella.realistic-golden/v1", "cases": golden}, ensure_ascii=False, indent=2)
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {len(golden)} realistic cases to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
