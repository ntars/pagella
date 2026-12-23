#!/usr/bin/env python3
"""Self-developed Chinese TrueType font generator.

Builds a small, deterministic stroke-based TrueType font from scratch without
borrowing any glyph outlines or metrics from third-party fonts. Glyphs are
synthetic geometric stroke patterns keyed by Unicode code point; their purpose
is to provide reproducible CJK metrics, glyph IDs, ToUnicode mapping and PDF
subsetting for offline regression fixtures.

Usage: python3 scripts/gen_selfhosted_font.py -o assets/fonts/PagellaSelfhosted.ttf
"""
from __future__ import annotations

import argparse
import glob
import json
import hashlib
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

UPM = 1000
ASCENT = 880
DESCENT = -120
STROKE = 70


def collect_characters(extra: str) -> list[str]:
    chars = set(
        " "
        + "".join(chr(c) for c in range(0x20, 0x7F))
        + "，。、；：？！（）《》「」『』【】…—〇"
        + extra
    )
    for path in ["scripts/gen_selfhosted_corpus.py"] + glob.glob("corpus/oracle/*.json"):
        try:
            chars.update(Path(path).read_text())
        except OSError:
            pass
    return sorted(
        c for c in chars
        if 0x20 <= ord(c) <= 0x7E
        or 0x3000 <= ord(c) <= 0x303F
        or 0x4E00 <= ord(c) <= 0x9FFF
        or 0xFF00 <= ord(c) <= 0xFFEF
    )


def rect(pen: TTGlyphPen, x0: float, y0: float, x1: float, y1: float) -> None:
    pen.moveTo((x0, y0))
    pen.lineTo((x1, y0))
    pen.lineTo((x1, y1))
    pen.lineTo((x0, y1))
    pen.closePath()


def glyph_for_char(ch: str) -> TTGlyphPen:
    pen = TTGlyphPen(None)
    code = ord(ch)
    digest = hashlib.sha256(code.to_bytes(4, "big")).digest()
    if ch == " ":
        return pen
    is_cjk = code >= 0x2E80
    box = (80, 60, 920, 940) if is_cjk else (100, 40, 400, 760)
    x0, y0, x1, y1 = box
    # Outer frame (left/right/bottom/top strokes) gives every glyph a
    # deterministic, non-empty outline.
    rect(pen, x0, y0, x0 + STROKE, y1)
    rect(pen, x1 - STROKE, y0, x1, y1)
    rect(pen, x0, y0, x1, y0 + STROKE)
    rect(pen, x0, y1 - STROKE, x1, y1)
    bits = int.from_bytes(digest[:4], "big")
    for row in range(3):
        if bits & (1 << row):
            y = y0 + STROKE + (y1 - y0 - 2 * STROKE) * (row + 1) // 4
            rect(pen, x0 + STROKE, y - STROKE // 2, x1 - STROKE, y + STROKE // 2)
    for col in range(2):
        if bits & (1 << (3 + col)):
            x = x0 + STROKE + (x1 - x0 - 2 * STROKE) * (col + 1) // 3
            rect(pen, x - STROKE // 2, y0 + STROKE, x + STROKE // 2, y1 - STROKE)
    return pen


def build_font(output: Path, extra: str) -> int:
    chars = collect_characters(extra)
    glyph_names = [".notdef"] + [f"uni{ord(c):04X}" for c in chars]
    glyphs = {}
    widths = []
    cmap = {}
    notdef = TTGlyphPen(None)
    rect(notdef, 60, 40, 940, 960)
    rect(notdef, 130, 110, 870, 890)
    glyphs[".notdef"] = notdef.glyph()
    widths.append(1000)
    for ch, name in zip(chars, glyph_names[1:]):
        glyphs[name] = glyph_for_char(ch).glyph()
        advance = 1000 if ord(ch) >= 0x2E80 else 500
        widths.append(advance)
        cmap[ord(ch)] = name

    fb = FontBuilder(UPM, isTTF=True)
    fb.setupGlyphOrder(glyph_names)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({name: (width, 0) for name, width in zip(glyph_names, widths)})
    fb.setupHorizontalHeader(ascent=ASCENT, descent=DESCENT, lineGap=0)
    fb.setupNameTable(
        {
            "familyName": "Pagella Selfhosted",
            "styleName": "Regular",
            "uniqueFontIdentifier": "PagellaSelfhosted-1.0",
            "fullName": "Pagella Selfhosted Regular",
            "psName": "PagellaSelfhosted-Regular",
            "version": "Version 1.0",
        }
    )
    fb.setupOS2(sTypoAscender=ASCENT, sTypoDescender=DESCENT, usWinAscent=ASCENT, usWinDescent=-DESCENT)
    fb.setupPost()
    fb.setupMaxp()
    output.parent.mkdir(parents=True, exist_ok=True)
    fb.save(str(output))
    return len(chars)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("-o", "--output", default="assets/fonts/PagellaSelfhosted.ttf")
    parser.add_argument("--chars", default="")
    args = parser.parse_args()
    count = build_font(Path(args.output), args.chars)
    print(f"generated {count} glyphs -> {args.output}")


if __name__ == "__main__":
    main()
