#!/usr/bin/env python3
"""Generates 30 deterministic synthetic VAT e-invoice XML samples + golden JSON.

All names/numbers are fictional (PII-free). Output:
  corpus/cn/invoice/invoice-XXX.xml
  corpus/cn/invoice/golden.json   (case_id -> expected fields)
"""
from __future__ import annotations

import json
import random
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "invoice"


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    rng = random.Random(20261226)
    golden = {}
    buyers = ["示例甲科技有限公司", "示例乙贸易有限公司", "示例丙服务中心", "示例丁建设有限公司"]
    sellers = ["示例戊电子有限公司", "示例己软件有限公司", "示例庚物流有限公司"]
    for i in range(30):
        case_id = f"invoice-{i + 1:03d}"
        amount = round(rng.uniform(10, 1000), 2)
        tax = round(amount * 0.13, 2)
        total = round(amount + tax, 2)
        fields = {
            "number": f"2511{rng.randint(10**15, 10**16 - 1)}",
            "code": f"0110024{rng.randint(100, 999):03d}",
            "date": f"2026-12-{rng.randint(1, 28):02d}",
            "buyer": rng.choice(buyers),
            "seller": rng.choice(sellers),
            "amount": f"{amount:.2f}",
            "tax": f"{tax:.2f}",
            "total": f"{total:.2f}",
            "check_code": f"{rng.randint(100000, 999999)}",
        }
        xml = f"""<?xml version="1.0" encoding="UTF-8"?>
<Invoice>
  <InvoiceNumber>{fields['number']}</InvoiceNumber>
  <InvoiceCode>{fields['code']}</InvoiceCode>
  <IssueDate>{fields['date']}</IssueDate>
  <BuyerName>{fields['buyer']}</BuyerName>
  <SellerName>{fields['seller']}</SellerName>
  <Amount>{fields['amount']}</Amount>
  <Tax>{fields['tax']}</Tax>
  <Total>{fields['total']}</Total>
  <CheckCode>{fields['check_code']}</CheckCode>
</Invoice>
"""
        (OUT / f"{case_id}.xml").write_text(xml, encoding="utf-8")
        golden[case_id] = fields
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote 30 invoice samples + golden.json to {OUT}")


if __name__ == "__main__":
    main()
