#!/usr/bin/env python3
"""Generates a 500-page self-developed synthetic scanned OCR corpus (K-07).

Reuses the deterministic template glyphs from gen_cn_ocr_corpus.py; pages use
self-authored DOCX truth text with scan-like noise, per-line jitter and a
red seal. Output: corpus/cn/ocr/bulk/ocr-bulk-XXX.png + golden_bulk.json
"""
from __future__ import annotations

import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_cn_ocr_corpus import (  # noqa: E402
    CELL, LINE, MARGIN, PAGE_H, PAGE_W, encode_png, glyph_template,
)

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "ocr" / "bulk"


def render(lines: list[str], seed: int) -> bytes:
    rng = random.Random(seed)
    rgb = bytearray([255] * (PAGE_W * PAGE_H * 3))
    for row, line in enumerate(lines):
        y0 = MARGIN + row * LINE
        jitter = rng.randint(-1, 1)
        x = MARGIN + jitter
        for ch in line:
            if ch == " ":
                x += CELL // 2
                continue
            tpl = glyph_template(ch)
            for gy in range(20):
                for gx in range(20):
                    if tpl[gy][gx]:
                        py, px = y0 + gy, x + gx
                        if 0 <= px < PAGE_W and 0 <= py < PAGE_H:
                            i = (py * PAGE_W + px) * 3
                            rgb[i] = rgb[i + 1] = rgb[i + 2] = 0
            x += CELL + rng.choice([0, 0, 0, 1])
    for _ in range(PAGE_W * PAGE_H // 60):
        i = rng.randrange(0, PAGE_W * PAGE_H) * 3
        v = rng.randint(205, 248)
        rgb[i] = rgb[i + 1] = rgb[i + 2] = v
    cx, cy, r = PAGE_W - 24, PAGE_H - 24, 12
    for y in range(cy - r, cy + r + 1):
        for x in range(cx - r, cx + r + 1):
            if (x - cx) ** 2 + (y - cy) ** 2 <= r * r and 0 <= x < PAGE_W and 0 <= y < PAGE_H:
                i = (y * PAGE_W + x) * 3
                rgb[i], rgb[i + 1], rgb[i + 2] = 245, 185, 185
    return bytes(rgb)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden = {}
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"]
    truths = [
        json.loads((ROOT / "corpus" / "oracle" / f"{e['sha256']}.json").read_text())
        for e in docx
    ]
    max_chars = (PAGE_W - 2 * MARGIN) // CELL
    for i in range(500):
        truth = truths[i % len(truths)]
        src_lines = [truth["title"], *(truth.get("paragraphs") or [])[:4]]
        lines: list[str] = []
        for raw in src_lines:
            while len(raw) > max_chars:
                lines.append(raw[:max_chars])
                raw = raw[max_chars:]
            if raw:
                lines.append(raw)
        lines = lines[:8]
        case_id = f"ocr-bulk-{i + 1:03d}"
        rgb = render(lines, seed=9000 + i)
        (OUT / f"{case_id}.png").write_bytes(encode_png(rgb, PAGE_W, PAGE_H))
        golden[case_id] = {"lines": lines}
    (OUT / "golden_bulk.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(golden)} bulk scanned pages to {OUT}")


if __name__ == "__main__":
    main()
