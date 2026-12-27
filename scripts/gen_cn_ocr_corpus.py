#!/usr/bin/env python3
"""Generates self-developed synthetic scanned OCR pages (W-04 / K-07).

Mirrors `pagella_understand::ocr_engine::glyph_template` (SHA-256 of the
character's UTF-8 bytes → deterministic 20x20 stroke bitmap). Renders lines
into RGB PNGs with light scanning noise and a red seal, then wraps each PNG
into an image-only PDF (no text layer). Output: corpus/cn/ocr/ + golden.json.
"""
from __future__ import annotations

import hashlib
import json
import random
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "ocr"
G = 20
CELL = 22
LINE = 30
MARGIN = 16
PAGE_W = 460
PAGE_H = 280


def glyph_template(ch: str) -> list[list[bool]]:
    g = [[False] * G for _ in range(G)]
    if ch == " ":
        return g

    def st(x: int, y: int) -> None:
        if x < G and y < G:
            g[y][x] = True

    for i in range(1, G - 1):
        st(1, i); st(G - 2, i); st(i, 1); st(i, G - 2)
    d = hashlib.sha256(ch.encode("utf-8")).digest()
    for i in range(8):
        hr = 2 + d[i] % (G - 4)
        vc = 2 + d[i + 8] % (G - 4)
        for x in range(3, G - 3):
            st(x, hr)
        for y in range(3, G - 3):
            st(vc, y)
    return g


def render_page(lines: list[str], seed: int, seal: bool = True) -> bytes:
    rng = random.Random(seed)
    rgb = bytearray([255] * (PAGE_W * PAGE_H * 3))
    for row, line in enumerate(lines):
        y0 = MARGIN + row * LINE
        x = MARGIN
        for ch in line:
            if ch == " ":
                x += CELL // 2
                continue
            tpl = glyph_template(ch)
            for gy in range(G):
                for gx in range(G):
                    if tpl[gy][gx]:
                        py, px = y0 + gy, x + gx
                        if px < PAGE_W and py < PAGE_H:
                            i = (py * PAGE_W + px) * 3
                            rgb[i] = rgb[i + 1] = rgb[i + 2] = 0
            x += CELL
    # Light scanning noise (gray pixels, removed by Otsu binarization).
    for _ in range(PAGE_W * PAGE_H // 80):
        i = rng.randrange(0, PAGE_W * PAGE_H) * 3
        v = rng.randint(200, 245)
        rgb[i] = rgb[i + 1] = rgb[i + 2] = v
    # Red seal in lower-right corner (outside text bands).
    if seal:
        cx, cy, r = PAGE_W - 24, PAGE_H - 24, 14
        for y in range(cy - r, cy + r + 1):
            for x in range(cx - r, cx + r + 1):
                if (x - cx) ** 2 + (y - cy) ** 2 <= r * r and 0 <= x < PAGE_W and 0 <= y < PAGE_H:
                    i = (y * PAGE_W + x) * 3
                    rgb[i], rgb[i + 1], rgb[i + 2] = 245, 185, 185
    return bytes(rgb)


def render_vertical_page(columns: list[str], seed: int) -> bytes:
    rng = random.Random(seed + 5000)
    rgb = bytearray([255] * (PAGE_W * PAGE_H * 3))
    max_rows = max(len(c) for c in columns)
    pitch = 24
    for col_idx, col in enumerate(columns):
        x0 = PAGE_W - MARGIN - (col_idx + 1) * pitch
        for row, ch in enumerate(col):
            if ch == " ":
                continue
            tpl = glyph_template(ch)
            y0 = MARGIN + row * pitch
            for gy in range(G):
                for gx in range(G):
                    if tpl[gy][gx]:
                        py, px = y0 + gy, x0 + gx
                        if px < PAGE_W and py < PAGE_H:
                            i = (py * PAGE_W + px) * 3
                            rgb[i] = rgb[i + 1] = rgb[i + 2] = 0
    for _ in range(PAGE_W * PAGE_H // 80):
        i = rng.randrange(0, PAGE_W * PAGE_H) * 3
        v = rng.randint(200, 245)
        rgb[i] = rgb[i + 1] = rgb[i + 2] = v
    return bytes(rgb)

def encode_png(rgb: bytes, width: int, height: int) -> bytes:
    raw = b"".join(b"\x00" + rgb[y * width * 3 : (y + 1) * width * 3] for y in range(height))

    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 6))
        + chunk(b"IEND", b"")
    )


def build_image_pdf(rgb: bytes, width: int, height: int) -> bytes:
    compressed = zlib.compress(rgb, 6)
    content = f"q {width} 0 0 {height} 0 0 cm /Im1 Do Q".encode()
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Resources << /XObject << /Im1 4 0 R >> >> /Contents 5 0 R >>".encode(),
        (
            f"<< /Type /XObject /Subtype /Image /Width {width} /Height {height} "
            f"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {len(compressed)} >>\nstream\n"
        ).encode() + compressed + b"\nendstream",
        f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"\nendstream",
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
    charset = set()
    import re
    cs = (ROOT / "crates" / "pagella-understand" / "src" / "ocr_engine" / "charset.rs").read_text(encoding="utf-8")
    charset.update(chr(int(x, 16)) for x in re.findall(r"\\u\{([0-9A-Fa-f]{4})\}", cs))
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"][:20]
    golden = {}
    for i, entry in enumerate(docx):
        case_id = f"ocr-{i + 1:03d}"
        truth = json.loads((ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json").read_text())
        title = truth["title"]
        paras = [p for p in (truth.get("paragraphs") or []) if all(c in charset or c == " " for c in p)]
        max_chars = (PAGE_W - 2 * MARGIN) // CELL
        raw_lines = [title, *paras[:3]]
        lines: list[str] = []
        for raw in raw_lines:
            # Wrap to the synthetic scan width so no glyph is clipped.
            while len(raw) > max_chars:
                lines.append(raw[:max_chars])
                raw = raw[max_chars:]
            if raw:
                lines.append(raw)
        rgb = render_page(lines, seed=1000 + i, seal=True)
        (OUT / f"{case_id}.png").write_bytes(encode_png(rgb, PAGE_W, PAGE_H))
        (OUT / f"{case_id}.pdf").write_bytes(build_image_pdf(rgb, PAGE_W, PAGE_H))
        golden[case_id] = {"lines": lines}
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    # Vertical column samples (right-to-left column order).
    vertical_golden = {}
    max_chars = (PAGE_H - 2 * MARGIN) // 24
    for i in range(10):
        case_id = f"ocr-vertical-{i + 1:03d}"
        a = "中文排版系统"[:max_chars]
        b = "研描识别引擎"[:max_chars]
        columns = [a, b]
        rgb = render_vertical_page(columns, seed=2000 + i)
        (OUT / f"{case_id}.png").write_bytes(encode_png(rgb, PAGE_W, PAGE_H))
        (OUT / f"{case_id}.pdf").write_bytes(build_image_pdf(rgb, PAGE_W, PAGE_H))
        vertical_golden[case_id] = {"columns": columns}
    (OUT / "golden_vertical.json").write_text(
        json.dumps(vertical_golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(golden)} horizontal and {len(vertical_golden)} vertical scanned pages to {OUT}")


if __name__ == "__main__":
    main()
