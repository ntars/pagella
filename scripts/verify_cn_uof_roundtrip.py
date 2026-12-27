#!/usr/bin/env python3
"""Verifies 20 self-hosted docx -> UOF -> PDF -> text round trips (K-04)."""
from __future__ import annotations

import json
import os
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))


def main() -> int:
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"][:20]
    failed = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for entry in docx:
            src = ROOT / "corpus" / entry["path"]
            truth = json.loads((ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json").read_text())
            uof = tmp / "out.uof"
            pdf = tmp / "back.pdf"
            r = subprocess.run([BIN, "convert", str(src), "-o", str(uof)], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {entry['id']} docx->uof: {r.stderr.strip()}")
                failed += 1
                continue
            r = subprocess.run([BIN, "convert", str(uof), "-o", str(pdf)], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {entry['id']} uof->pdf: {r.stderr.strip()}")
                failed += 1
                continue
            t = subprocess.run([BIN, "text", str(pdf)], capture_output=True, text=True).stdout
            if truth["title"] not in t.replace("\n", ""):
                print(f"FAIL {entry['id']} title missing after uof roundtrip")
                failed += 1
    print(f"uof roundtrip: {len(docx)} samples, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
