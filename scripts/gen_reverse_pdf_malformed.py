#!/usr/bin/env python3
"""Generates malformed PDF recovery samples (X-01).

Base PDF is built directly in Python; each variant breaks one structural
assumption (missing xref, bad offsets, wrong /Length, missing endobj, ...).
"""
from __future__ import annotations

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "reverse" / "pdf-malformed"


def base_pdf() -> bytes:
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    ]
    content = b"BT /F1 12 Tf 20 100 Td (Malformed recovery) Tj ET"
    objects.append(b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream")
    pdf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for index, body in enumerate(objects, start=1):
        offsets.append(len(pdf))
        pdf += b"%d 0 obj\n" % index + body + b"\nendobj\n"
    xref = len(pdf)
    pdf += b"xref\n0 %d\n" % (len(objects) + 1)
    pdf += b"0000000000 65535 f \n"
    for offset in offsets:
        pdf += b"%010d 00000 n \n" % offset
    pdf += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (
        len(objects) + 1,
        xref,
    )
    return bytes(pdf)


def variants(base: bytes) -> dict[str, bytes]:
    out: dict[str, bytes] = {}
    xref_pos = base.rfind(b"xref\n0 ")
    out["missing-xref.pdf"] = base[:xref_pos]
    out["wrong-xref-offsets.pdf"] = re.sub(
        rb"(\d{10}) 00000 n", b"0000009999 00000 n", base
    )
    out["wrong-length.pdf"] = base.replace(b"/Length 62", b"/Length 9999").replace(
        b"/Length 60", b"/Length 9999"
    ).replace(b"/Length 61", b"/Length 9999")
    out["missing-endobj.pdf"] = base.replace(b"/Contents 5 0 R >>\nendobj", b"/Contents 5 0 R >>", 1)
    out["truncated-tail.pdf"] = base[:-10]
    out["no-trailer.pdf"] = re.sub(rb"trailer\n<<[^\n]*\n", b"", base)
    out["bad-startxref.pdf"] = re.sub(rb"startxref\n\d+", b"startxref\n1", base)
    return out


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    base = base_pdf()
    samples = variants(base)
    golden = {}
    for name, data in samples.items():
        (OUT / name).write_bytes(data)
        golden[name] = {"text": "Malformed recovery"}
    (OUT / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(samples)} malformed PDF samples to {OUT}")


if __name__ == "__main__":
    main()
