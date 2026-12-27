#!/usr/bin/env python3
"""Generates synthetic scanned invoice pages for OCR + invoice field extraction (K-07).

Uses the self-developed template glyphs from gen_cn_ocr_corpus.py.
Output: corpus/cn/ocr/invoice-XXX.png + invoice_golden.json
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_cn_ocr_corpus import (  # noqa: E402
    CELL, LINE, MARGIN, build_image_pdf, encode_png, glyph_template,
)
import random  # noqa: E402

INV_W = 620
INV_H = 360

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "ocr"

CASES = [
    {
        "number": "25112000000012345678",
        "code": "011002400111",
        "date": "2026-12-01",
        "buyer": "华信科技有限公司",
        "seller": "中原能源集团",
        "amount": "100.00",
        "tax": "13.00",
        "total": "113.00",
        "check_code": "123456",
    },
    {
        "number": "25112000000087654321",
        "code": "011002400222",
        "date": "2026-12-27",
        "buyer": "甲方公司",
        "seller": "乙方公司",
        "amount": "250.00",
        "tax": "32.50",
        "total": "282.50",
        "check_code": "654321",
    },
]


def lines_for(case: dict[str, str]) -> list[str]:
    return [
        "发票号码：" + case["number"],
        "发票代码：" + case["code"],
        "开票日期：" + case["date"],
        "购买方名称：" + case["buyer"],
        "销售方名称：" + case["seller"],
        "金额：" + case["amount"],
        "税额：" + case["tax"],
        "价税合计：" + case["total"],
        "校验码：" + case["check_code"],
    ]


def render_invoice(lines: list[str], seed: int) -> bytes:
    rng = random.Random(seed)
    rgb = bytearray([255] * (INV_W * INV_H * 3))
    for row, line in enumerate(lines):
        y0 = MARGIN + row * LINE
        x = MARGIN
        for ch in line:
            tpl = glyph_template(ch)
            for gy in range(20):
                for gx in range(20):
                    if tpl[gy][gx]:
                        py, px = y0 + gy, x + gx
                        if 0 <= px < INV_W and 0 <= py < INV_H:
                            i = (py * INV_W + px) * 3
                            rgb[i] = rgb[i + 1] = rgb[i + 2] = 0
            x += CELL
    for _ in range(INV_W * INV_H // 80):
        i = rng.randrange(0, INV_W * INV_H) * 3
        v = rng.randint(205, 248)
        rgb[i] = rgb[i + 1] = rgb[i + 2] = v
    cx, cy, r = INV_W - 24, INV_H - 24, 12
    for y in range(cy - r, cy + r + 1):
        for x in range(cx - r, cx + r + 1):
            if (x - cx) ** 2 + (y - cy) ** 2 <= r * r and 0 <= x < INV_W and 0 <= y < INV_H:
                i = (y * INV_W + x) * 3
                rgb[i], rgb[i + 1], rgb[i + 2] = 245, 185, 185
    return bytes(rgb)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden = {}
    max_chars = (INV_W - 2 * MARGIN) // CELL
    for index, case in enumerate(CASES):
        case_id = f"invoice-{index + 1:03d}"
        lines = []
        for raw in lines_for(case):
            if len(raw) > max_chars:
                raise SystemExit(f"invoice line too long for scan page: {raw!r} ({len(raw)} > {max_chars})")
            lines.append(raw)
        rgb = render_invoice(lines, seed=7000 + index)
        (OUT / f"{case_id}.png").write_bytes(encode_png(rgb, INV_W, INV_H))
        (OUT / f"{case_id}.pdf").write_bytes(build_image_pdf(rgb, INV_W, INV_H))
        golden[case_id] = case
    (OUT / "invoice_golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(golden)} scanned invoice pages to {OUT}")


if __name__ == "__main__":
    main()
