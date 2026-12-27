#!/usr/bin/env python3
"""Generates 20 synthetic CAJ1 containers + golden.json (self-developed corpus).

All text is fictional (sample content), no third-party document data.
Output: corpus/cn/caj/caj-XXX.caj and corpus/cn/caj/golden.json
"""
from __future__ import annotations

import json
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "cn" / "caj"


def build_caj(text: str, meta: dict[str, str], pages: int) -> bytes:
    page_count = max(1, pages)
    header_size = 32
    toc_offset = header_size
    toc_size = page_count * 12
    text_offset = toc_offset + toc_size
    meta_text = "".join(f"{k}={v}\n" for k, v in meta.items())
    meta_offset = text_offset + len(text.encode())
    body = []
    body.append(b"CAJ1")
    body.append(struct.pack("<HH", 1, 0))
    body.append(struct.pack("<I", page_count))
    body.append(struct.pack("<IIIII", toc_offset, text_offset, len(text.encode()), meta_offset, len(meta_text.encode())))
    for i in range(page_count):
        body.append(struct.pack("<III", i + 1, text_offset, len(text.encode())))
    body.append(text.encode())
    body.append(meta_text.encode())
    return b"".join(body)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden = {}
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"][:20]
    for i, entry in enumerate(docx):
        case_id = f"caj-{i + 1:03d}"
        truth = json.loads((ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json").read_text())
        title = truth["title"]
        paragraphs = truth.get("paragraphs") or []
        text = title + "\n" + "\n".join(paragraphs) + "\n"
        meta = {"title": title, "journal": truth.get("category", ""), "year": "2026", "pages": "2"}
        (OUT / f"{case_id}.caj").write_bytes(build_caj(text, meta, 2))
        golden[case_id] = {
            "title": title,
            "text": text,
            "metadata": {**meta, "title": title},
            "pages": 2,
        }
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote 20 CAJ samples + golden.json to {OUT}")


if __name__ == "__main__":
    main()
