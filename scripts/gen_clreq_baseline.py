#!/usr/bin/env python3
"""Freezes a self-rendered baseline for 8 clreq sample pages (W-07).

Each page uses one GB/T 9704-2012 template with a body that exercises
punctuation compression, kinsoku (line-start/line-end), mixed CJK/Latin,
digit+unit non-breaking, document grid and first-line indent.
PNG SHA-256 hashes go to corpus/golden-render/clreq/baseline.json.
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
OUT = ROOT / "corpus" / "golden-render" / "clreq" / "baseline.json"
TEMPLATES = [
    "gongwen-notice", "gongwen-bulletin", "gongwen-report", "gongwen-request",
    "gongwen-reply", "gongwen-letter", "gongwen-minutes", "gongwen-decision",
]

BODY = """# 关于开展年度检查工作的通知
各部门：现将年度检查工作安排通知如下。
一、工作要求：请综合办公室于本月底前报送书面材料，逾期不予受理。
二、技术指标：服务器12台、网络交换机3.5kg、预算1,000元，完成率95%。
三、中西文混排：Pagella 文档引擎支持 PDF、OFD、DOCX 与 EPUB。
四、标点测试：天地，玄黄。宇宙（洪荒）……日月盈昃！
五、数字不拆：2026年12月27日，编号 001-002。
"""


def main() -> int:
    if not BIN.exists():
        print("pagella binary not found", file=sys.stderr)
        return 2
    OUT.parent.mkdir(parents=True, exist_ok=True)
    baseline = {}
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        md = tmp / "body.md"
        md.write_text(BODY, encoding="utf-8")
        for template in TEMPLATES:
            pdf = tmp / f"{template}.pdf"
            r = subprocess.run(
                [str(BIN), "typeset", "--template", template, str(md), "-o", str(pdf)],
                capture_output=True, text=True,
            )
            if r.returncode != 0:
                print(f"FAIL {template}: typeset: {r.stderr.strip()}", file=sys.stderr)
                return 1
            pages = tmp / f"pages-{template}"
            pages.mkdir()
            r = subprocess.run(
                [str(BIN), "render", str(pdf), "-o", str(pages), "--dpi", "72"],
                capture_output=True, text=True,
            )
            if r.returncode != 0:
                print(f"FAIL {template}: render: {r.stderr.strip()}", file=sys.stderr)
                return 1
            png = pages / "page-0001.png"
            baseline[template] = hashlib.sha256(png.read_bytes()).hexdigest()
    OUT.write_text(json.dumps(baseline, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {len(baseline)} clreq baseline hashes to {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
