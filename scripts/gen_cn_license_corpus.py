#!/usr/bin/env python3
"""Generates 20 deterministic synthetic license XML samples + golden JSON.

All identifiers/names are fictional (PII-free).
Output: corpus/cn/license/license-XXX.xml + golden.json
"""
from __future__ import annotations

import json
import random
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "license"


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    rng = random.Random(20261227)
    golden = {}
    names = ["示例一测试有限公司", "示例二科技有限公司", "示例三商贸有限公司", "示例四服务有限公司"]
    addresses = ["示例市示例区示例路1号", "示例市示例区示例路2号", "示例市示例区示例路3号"]
    for i in range(20):
        case_id = f"license-{i + 1:03d}"
        kinds = ["营业执照", "身份证", "发票", "电子合同", "软件许可证", "技术专利"]
        fields = {
            "kind": rng.choice(kinds),
            "name": rng.choice(names),
            "id_number": f"91000000MA{rng.randint(10**7, 10**8 - 1)}X",
            "address": rng.choice(addresses),
            "authority": "示例市市场监督管理局",
            "validity": f"2026-01-01 至 {rng.randint(2036, 2046)}-01-01",
        }
        xml = f"""<?xml version="1.0" encoding="UTF-8"?>
<License>
  <Kind>{fields['kind']}</Kind>
  <Name>{fields['name']}</Name>
  <IdNumber>{fields['id_number']}</IdNumber>
  <Address>{fields['address']}</Address>
  <Authority>{fields['authority']}</Authority>
  <Validity>{fields['validity']}</Validity>
</License>
"""
        (OUT / f"{case_id}.xml").write_text(xml, encoding="utf-8")
        golden[case_id] = fields
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote 20 license samples + golden.json to {OUT}")


if __name__ == "__main__":
    main()
