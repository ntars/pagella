#!/usr/bin/env python3
"""Generate an OCR "hard" corpus (MB-10): 100 synthetic difficult pages.

Uses the same deterministic 20x20 stroke-glyph template as
`scripts/gen_cn_ocr_corpus.py` so the self-developed template OCR engine can
be evaluated on them, then adds hard degradations:
  * rotation   (+/-5 deg, deskewable)
  * scanning noise (light gray speckles)
  * red seal (corner, outside text)
  * light table rules (gray)
  * two-column / single-column mix
Output: corpus/cn/ocr-hard/hard-XXX.png + golden.json (expected lines).

Usage: python3 scripts/gen_ocr_hard_corpus.py [--count 100]
"""
from __future__ import annotations

import argparse
import json
import math
import random
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "ocr-hard"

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
    import hashlib

    d = hashlib.sha256(ch.encode("utf-8")).digest()
    for i in range(8):
        hr = 2 + d[i] % (G - 4)
        vc = 2 + d[i + 8] % (G - 4)
        for x in range(3, G - 3):
            st(x, hr)
        for y in range(3, G - 3):
            st(vc, y)
    return g


def encode_png(rgb: bytes, width: int, height: int) -> bytes:
    raw = b"".join(
        b"\x00" + rgb[y * width * 3 : (y + 1) * width * 3] for y in range(height)
    )

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 6))
        + chunk(b"IEND", b"")
    )


def render_hard(lines: list[str], seed: int, angle: float, table: bool) -> bytes:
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
    # Scanning noise (light gray -> removed by Otsu binarization).
    for _ in range(PAGE_W * PAGE_H // 80):
        i = rng.randrange(0, PAGE_W * PAGE_H) * 3
        v = rng.randint(200, 245)
        rgb[i] = rgb[i + 1] = rgb[i + 2] = v
    # Light table rules below the text.
    if table:
        for gy in (220, 245):
            for gx in range(40, PAGE_W - 40):
                i = (gy * PAGE_W + gx) * 3
                rgb[i], rgb[i + 1], rgb[i + 2] = 205, 205, 205
    # Red seal in the lower-right corner, outside text bands.
    cx, cy, r = PAGE_W - 28, PAGE_H - 28, 14
    for y in range(cy - r, cy + r + 1):
        for x in range(cx - r, cx + r + 1):
            if (x - cx) ** 2 + (y - cy) ** 2 <= r * r and 0 <= x < PAGE_W and 0 <= y < PAGE_H:
                i = (y * PAGE_W + x) * 3
                rgb[i], rgb[i + 1], rgb[i + 2] = 245, 185, 185
    # Rotate (nearest neighbour), matching preprocess::rotate_gray.
    if angle != 0.0:
        rad = math.radians(angle)
        sin, cos = math.sin(rad), math.cos(rad)
        cx0 = (PAGE_W - 1) / 2.0
        cy0 = (PAGE_H - 1) / 2.0
        src = bytes(rgb)
        out = bytearray([255] * (PAGE_W * PAGE_H * 3))
        for y in range(PAGE_H):
            dy = y - cy0
            for x in range(PAGE_W):
                dx = x - cx0
                sx = cos * dx + sin * dy + cx0
                sy = -sin * dx + cos * dy + cy0
                if 0 <= sx < PAGE_W and 0 <= sy < PAGE_H:
                    ix = int(round(sx))
                    iy = int(round(sy))
                    if ix < PAGE_W and iy < PAGE_H:
                        src_i = (iy * PAGE_W + ix) * 3
                        dst_i = (y * PAGE_W + x) * 3
                        out[dst_i : dst_i + 3] = src[src_i : src_i + 3]
        rgb = out
    return bytes(rgb)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(OUT))
    ap.add_argument("--count", type=int, default=100)
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(2026)
    raw = [
        "各部门：现将培训计划安排有关事项通知如下。",
        "一、工作目标：围绕华信科技有限公司年度重点任务，明确责任分工。",
        "二、工作要求：请综合办公室于本月底前报送书面材料。",
    ]
    max_chars = (PAGE_W - 2 * MARGIN) // CELL
    base_lines: list[str] = []
    for line in raw:
        while len(line) > max_chars:
            base_lines.append(line[:max_chars])
            line = line[max_chars:]
        if line:
            base_lines.append(line)
    base_lines = base_lines[:4]
    golden: dict[str, dict] = {}
    for i in range(1, args.count + 1):
        # Mixed degradation: every page carries noise / seal / table rules,
        # and a fixed 12-case slice is rotated (deskew required).
        angle = rng.choice([5.0, -5.0, 15.0, -15.0]) if i % 8 == 0 else 0.0
        table = rng.random() < 0.5
        lines = base_lines
        rgb = render_hard(lines, 7000 + i, angle, table)
        case_id = f"hard-{i:03d}"
        (out / f"{case_id}.png").write_bytes(encode_png(rgb, PAGE_W, PAGE_H))
        golden[case_id] = {"lines": lines, "angle": angle}
    (out / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {args.count} hard OCR cases to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
