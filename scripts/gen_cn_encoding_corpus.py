#!/usr/bin/env python3
"""Generates the self-developed GB18030-2022 encoding corpus (K-05).

Outputs:
  * corpus/cn/encoding/golden_table.tsv — full code point <-> GB18030 bytes map
  * corpus/cn/encoding/sample-NNN.txt   — 100 GB18030 text samples
  * corpus/cn/encoding/golden.json      — sample id -> UTF-8 text truth
"""
from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "encoding"


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    entries = []
    for cp in range(0x80, 0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        ch = chr(cp)
        try:
            encoded = ch.encode("gb18030")
        except Exception:
            continue
        # Complete two-byte mapping + the start/end of every four-byte range.
        if len(encoded) == 2:
            entries.append(f"U+{cp:04X}\t{encoded.hex().upper()}")
        elif len(encoded) == 4 and (cp == 0x80 or (cp - 1) not in range_map if False else True):
            pass
    # Four-byte range boundaries from the full scan.
    four = []
    for cp in range(0x80, 0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        try:
            encoded = chr(cp).encode("gb18030")
        except Exception:
            continue
        if len(encoded) == 4:
            four.append((cp, encoded.hex().upper()))
    range_boundaries = []
    for index, (cp, hex_bytes) in enumerate(four):
        prev_cp = four[index - 1][0] if index > 0 else None
        next_cp = four[index + 1][0] if index + 1 < len(four) else None
        if prev_cp is None or prev_cp != cp - 1 or next_cp is None or next_cp != cp + 1:
            range_boundaries.append((cp, hex_bytes))
    for cp, hex_bytes in range_boundaries:
        entries.append(f"U+{cp:04X}\t{hex_bytes}")
    entries.sort(key=lambda line: int(line.split("\t")[0][2:], 16))
    (OUT / "golden_table.tsv").write_text("\n".join(entries) + "\n", encoding="utf-8")

    # 100 text samples assembled from intra-GB18030 CJK + ASCII/digits.
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"]
    golden = {}
    for i in range(100):
        entry = docx[i % len(docx)]
        truth = json.loads((ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json").read_text())
        parts = [truth["title"], *(truth.get("paragraphs") or [])[:2]]
        text = "\n".join(parts) + "\n"
        case_id = f"sample-{i + 1:03d}"
        (OUT / f"{case_id}.txt").write_bytes(text.encode("gb18030"))
        golden[case_id] = {"text": text}
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote golden table ({len(entries)} entries) and {len(golden)} samples to {OUT}")


if __name__ == "__main__":
    main()
