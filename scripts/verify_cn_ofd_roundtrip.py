#!/usr/bin/env python3
"""Verifies 20 self-hosted docx -> OFD -> PDF -> text round trips (K-04/W-11)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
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
            ofd = tmp / "out.ofd"
            pdf = tmp / "back.pdf"
            r = subprocess.run([BIN, "convert", str(src), "-o", str(ofd)], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {entry['id']} docx->ofd: {r.stderr.strip()}")
                failed += 1
                continue
            v = subprocess.run([BIN, "validate", str(ofd), "--profile", "ofd11"], capture_output=True, text=True)
            if v.returncode != 0:
                print(f"FAIL {entry['id']} ofd11 validate: {v.stdout.strip()} {v.stderr.strip()}")
                failed += 1
                continue
            r = subprocess.run([BIN, "convert", str(ofd), "-o", str(pdf)], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {entry['id']} ofd->pdf: {r.stderr.strip()}")
                failed += 1
                continue
            t = subprocess.run([BIN, "text", str(pdf)], capture_output=True, text=True).stdout
            flat = t.replace("\n", "")
            if truth["title"] not in flat:
                print(f"FAIL {entry['id']} title missing after roundtrip")
                failed += 1
    print(f"ofd roundtrip: {len(docx)} samples, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
