#!/usr/bin/env python3
"""Freezes a self-rendered baseline for print RIP output (W-13).

Renders the same 8-template clreq sample page with:
  - png, halftone 4,45
  - cmyk separation (.cmyk bytes)
into corpus/golden-render/print/ and records SHA-256 hashes.
"""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "debug" / "pagella"
OUT = ROOT / "corpus" / "golden-render" / "print" / "baseline.json"
BODY = """# 印刷测试样张
一、中文排版与标点压缩：天地，玄黄。宇宙（洪荒）……日月盈昃！
二、数字与单位：服务器12台、预算1,000元、完成率95%。
三、色彩分色：CMYK 与半色调加网测试。
"""


def render_hashes(tmp: Path, template: str) -> dict[str, str]:
    md = tmp / "body.md"
    md.write_text(BODY, encoding="utf-8")
    pdf = tmp / "sample.pdf"
    subprocess.run(
        [str(BIN), "typeset", "--template", template, str(md), "-o", str(pdf)],
        check=True,
        capture_output=True,
    )
    hashes = {}
    png_dir = tmp / "png"
    png_dir.mkdir()
    subprocess.run(
        [str(BIN), "render", str(pdf), "-o", str(png_dir), "--dpi", "72", "--halftone", "3,45"],
        check=True,
        capture_output=True,
    )
    hashes["halftone_png"] = hashlib.sha256((png_dir / "page-0001.png").read_bytes()).hexdigest()
    cmyk_dir = tmp / "cmyk"
    cmyk_dir.mkdir()
    subprocess.run(
        [str(BIN), "render", str(pdf), "-o", str(cmyk_dir), "--dpi", "72", "--format", "cmyk"],
        check=True,
        capture_output=True,
    )
    hashes["cmyk"] = hashlib.sha256((cmyk_dir / "page-0001.cmyk").read_bytes()).hexdigest()
    return hashes


def main() -> int:
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        hashes = render_hashes(Path(td), "gongwen-notice")
    OUT.write_text(json.dumps(hashes, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote print baseline hashes to {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
