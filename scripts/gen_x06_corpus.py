#!/usr/bin/env python3
"""Generates 30 synthetic filter-corpus PDFs for X-06 reverse decoding tests.

Each PDF stores the same visible text as a page content stream encoded with a
different PDF filter (or chain): ASCIIHex, ASCII85, RunLength, Flate, Flate with
PNG/TIFF predictors, and mixed chains. Golden text is in golden.json.
"""
from __future__ import annotations

import base64
import json
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "x06"


def run_length_encode(data: bytes) -> bytes:
    out = bytearray()
    i = 0
    while i < len(data):
        run = 1
        while i + run < len(data) and data[i + run] == data[i] and run < 127:
            run += 1
        if run >= 3:
            out.append(257 - run)
            out.append(data[i])
            i += run
        else:
            start = i
            lit = bytearray()
            while i < len(data) and len(lit) < 128:
                if i + 2 < len(data) and data[i] == data[i + 1] == data[i + 2]:
                    break
                lit.append(data[i])
                i += 1
            out.append(len(lit) - 1)
            out.extend(lit)
            if i == start:
                break
    out.append(128)
    return bytes(out)


def ascii_hex(data: bytes) -> bytes:
    return data.hex().upper().encode() + b">"


def ascii85(data: bytes) -> bytes:
    return base64.a85encode(data, adobe=True)


def flate(data: bytes) -> bytes:
    return zlib.compress(data, 6)


def png_predictor(data: bytes) -> bytes:
    # Single row, filter type 0 (None), Columns = len(data).
    return b"\x00" + data


def encode(kind: int, data: bytes) -> tuple[str, bytes, str]:
    """Returns (PDF /Filter value, encoded bytes, DecodeParms extra dict)."""
    mode = kind % 7

    if mode == 0:
        return "/ASCIIHexDecode", ascii_hex(data), ""
    if mode == 1:
        return "/ASCII85Decode", ascii85(data), ""
    if mode == 2:
        return "/RunLengthDecode", run_length_encode(data), ""
    if mode == 3:
        return "/FlateDecode", flate(data), ""
    if mode == 4:
        return "/FlateDecode", flate(png_predictor(data)), f"/DecodeParms << /Predictor 12 /Columns {len(data)} /Colors 1 /BitsPerComponent 8 >>"
    if mode == 5:
        # Chain: ASCIIHexDecode then FlateDecode.
        return "[/ASCIIHexDecode /FlateDecode]", ascii_hex(flate(data)), ""
    return "[/ASCII85Decode /FlateDecode]", ascii85(flate(data)), ""


def build_pdf(content_obj: bytes, filter_value: str, extra: str) -> bytes:
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 120] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
        f"<< /Length {len(content_obj)} /Filter {filter_value} {extra} >>\nstream\n".encode()
        + content_obj
        + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    pdf = bytearray(b"%PDF-1.4\n")
    offsets = []
    for i, body in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf.extend(f"{i} 0 obj\n".encode() + body + b"\nendobj\n")
    xref = len(pdf)
    pdf.extend(b"xref\n0 6\n0000000000 65535 f \n")
    for off in offsets:
        pdf.extend(f"{off:010} 00000 n \n".encode())
    pdf.extend(f"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())
    return bytes(pdf)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden = {}
    for i in range(30):
        case_id = f"x06-{i + 1:03d}"
        text = f"Filter sample {i + 1:03d}"
        plain = f"BT /F1 12 Tf 10 70 Td ({text}) Tj ET".encode()
        filter_value, encoded, extra = encode(i, plain)
        (OUT / f"{case_id}.pdf").write_bytes(build_pdf(encoded, filter_value, extra))
        golden[case_id] = {"filter": filter_value, "text": text}
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {len(golden)} filter corpus PDFs to {OUT}")


if __name__ == "__main__":
    main()
