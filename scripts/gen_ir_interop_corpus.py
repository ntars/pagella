#!/usr/bin/env python3
"""Generates corpus/ir-interop: 10 groups x 4 formats (docx/pdf/pptx/epub).

Each group is derived from one self-authored DOCX and converted with the
self-developed `pagella convert` into the other formats.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
OUT = ROOT / "corpus" / "ir-interop"


def main() -> int:
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"][:10]
    golden = {}
    for index, entry in enumerate(docx, start=1):
        group = OUT / f"group-{index:02d}"
        group.mkdir(parents=True, exist_ok=True)
        truth = json.loads((ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json").read_text())
        src = ROOT / "corpus" / entry["path"]
        shutil.copyfile(src, group / "a.docx")
        for ext in ("pdf", "pptx", "epub"):
            out = group / f"a.{ext}"
            proc = subprocess.run(
                [BIN, "convert", str(src), "-o", str(out)], capture_output=True, text=True
            )
            if proc.returncode != 0:
                print(f"FAIL {group.name} convert {ext}: {proc.stderr.strip()}")
                return 1
        golden[group.name] = {"title": truth["title"], "formats": ["docx", "pdf", "pptx", "epub"]}
    (OUT / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(golden)} x 4 ir-interop samples to {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
