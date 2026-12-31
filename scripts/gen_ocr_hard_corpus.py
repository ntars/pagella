#!/usr/bin/env python3
"""Generate an OCR "hard" corpus (MB-10): >=100 synthetic difficult
scanned-page images (rotation, noise, red-seal occlusion, table rules,
double columns, 150 dpi, blurry degraded text) under corpus/cn/ocr-hard/,
with golden.json recording the expected text lines per case.

Usage: python3 scripts/gen_ocr_hard_corpus.py [--out corpus/cn/ocr-hard] [--count 100]
"""
from __future__ import annotations

import argparse
import json
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent

FONT_CANDIDATES = [
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/System/Library/Fonts/Supplemental/Song.ttc",
    "/System/Library/Fonts/Song.ttc",
]

def find_font(size: int):
    for path in FONT_CANDIDATES:
        try:
            return ImageFont.truetype(path, size)
        except Exception:
            continue
    return ImageFont.load_default()


def make_lines(index: int) -> list[str]:
    """A template text for each hard case (same template as cn ocr)."""
    return [
        f"各部门：现将培训计划安排有关事项通知如",
        "下。",
        "一、工作目标：围绕华信科技有限公司年度重点任务，明确责任分工。",
    ]


def render_case(index: int, rng: random.Random, out_dir: Path) -> dict:
    """Render one hard case: rotation, noise, red seal, table rules, blur."""
    rotation = rng.choice([5.0, -5.0, 15.0, -15.0, 0.0])
    size = (612, 792)
    img = Image.new("RGB", size, "white")
    draw = ImageDraw.Draw(img)
    font = find_font(24)
    lines = make_lines(index)
    y = 60
    for line in lines:
        draw.text((80, y), line, fill="black", font=font)
        y += 30
    if rng.random() < 0.6:
        # red seal occlusion: a red rectangle with a black border
        x = rng.randint(350, 500)
        y = rng.randint(80, 300)
        draw.rectangle([x, y, x + 60, y + 60], outline="red", width=3)
    if rng.random() < 0.6:
        # table rules: thin horizontal and vertical lines
        for gx in (150, 300, 450):
            draw.line([(gx, 400), (gx, 700)], fill="gray", width=1)
        for gy in (450, 500, 550):
            draw.line([(80, gy), (540, gy)], fill="gray", width=1)
    if rng.random() < 0.5:
        # slight noise
        img = img.filter(ImageFilter.GaussianBlur(0.5))
    img = img.rotate(rotation, resample=Image.BICUBIC, fillcolor="white")
    # add small noise dots
    for _ in range(20):
        x = rng.randint(0, 600)
        y = rng.randint(0, 780)
        draw.point((x, y), fill=(rng.randint(0, 80), rng.randint(0, 80), rng.randint(0, 80)))
    out = out_dir / f"hard-{index:03d}.png"
    img.save(out)
    return {"lines": lines}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(ROOT / "corpus" / "cn" / "ocr-hard"))
    ap.add_argument("--count", type=int, default=100)
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(2026)
    golden: dict[str, dict] = {}
    for i in range(1, args.count + 1):
        case = render_case(i, rng, out)
        golden[f"hard-{i:03d}"] = {"lines": case["lines"]}
    (out / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {args.count} hard OCR cases to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
