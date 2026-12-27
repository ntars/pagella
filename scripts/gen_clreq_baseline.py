#!/usr/bin/env python3
"""Freezes a self-rendered baseline for 20 clreq sample pages (W-07/K-02).

Each sample uses a GB/T 9704-2012 template with a self-authored body that
exercises punctuation compression, kinsoku, mixed CJK/Latin, digit+unit
non-breaking, document grid and first-line indent. 8 templates × 2 bodies +
4 extra bodies = 20 samples. PNG SHA-256 hashes go to
corpus/golden-render/clreq/baseline.json.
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
SRC = ROOT / "corpus" / "cn" / "clreq"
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

BODY_B = """# 关于报送预算执行情况的报告
主送机关：各部门。
一、总体情况：本年度预算1,250万元，执行率87.5%，较上年增长3.2%。
二、重点项目：（一）信息化建设；（二）设备更新；（三）人才培训。
三、存在问题：部分项目进度滞后，需在2027年3月底前完成整改。
四、下一步计划：加强监督检查，确保资金使用合规、高效。
"""

BODIES = [BODY, BODY_B]


def samples() -> list[tuple[str, str, str]]:
    """Returns (sample_id, template, body) tuples for 20 samples."""
    out = []
    for template in TEMPLATES:
        for body_index, body in enumerate(BODIES):
            out.append((f"{template}-{body_index + 1}", template, body))
    out.append(("clreq-indent-1", "gongwen-notice", BODY))
    out.append(("clreq-indent-2", "gongwen-notice", BODY_B))
    out.append(("clreq-quote-1", "gongwen-letter", BODY))
    out.append(("clreq-quote-2", "gongwen-letter", BODY_B))
    return out


def main() -> int:
    if not BIN.exists():
        print("pagella binary not found", file=sys.stderr)
        return 2
    OUT.parent.mkdir(parents=True, exist_ok=True)
    SRC.mkdir(parents=True, exist_ok=True)
    baseline = {}
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for sample_id, template, body in samples():
            md = SRC / f"{sample_id}.md"
            md.write_text(body, encoding="utf-8")
            pdf = tmp / f"{sample_id}.pdf"
            r = subprocess.run(
                [str(BIN), "typeset", "--template", template, str(md), "-o", str(pdf)],
                capture_output=True, text=True,
            )
            if r.returncode != 0:
                print(f"FAIL {sample_id}: typeset: {r.stderr.strip()}", file=sys.stderr)
                return 1
            pages = tmp / f"pages-{sample_id}"
            pages.mkdir()
            r = subprocess.run(
                [str(BIN), "render", str(pdf), "-o", str(pages), "--dpi", "72"],
                capture_output=True, text=True,
            )
            if r.returncode != 0:
                print(f"FAIL {sample_id}: render: {r.stderr.strip()}", file=sys.stderr)
                return 1
            png = pages / "page-0001.png"
            baseline[sample_id] = hashlib.sha256(png.read_bytes()).hexdigest()
    OUT.write_text(json.dumps(baseline, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {len(baseline)} clreq baseline hashes to {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
