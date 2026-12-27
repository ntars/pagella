#!/usr/bin/env python3
"""Verifies the 30 self-authored encrypted PDF samples (X-01, R2–R6)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
DIR = ROOT / "corpus" / "reverse" / "pdf"

FLAGS = [
    (4, "print"),
    (8, "modify"),
    (16, "copy"),
    (32, "annotate"),
    (256, "fill_forms"),
    (512, "accessibility"),
    (1024, "assemble"),
    (2048, "high_quality_print"),
]


def expected_flags(p: int) -> list[str]:
    bits = p & 0xFFFFFFFF
    return [name for bit, name in FLAGS if bits & bit]


def main() -> int:
    golden = json.loads((DIR / "golden.json").read_text(encoding="utf-8"))
    failed = checked = 0
    for name, want in golden.items():
        src = DIR / name
        # 1) reverse inspect without password.
        ins = subprocess.run([BIN, "reverse", "inspect", str(src)], capture_output=True, text=True)
        if ins.returncode != 0:
            print(f"FAIL {name} inspect: {ins.stderr.strip()}")
            failed += 1
            continue
        report = json.loads(ins.stdout)
        enc = report.get("encryption") or {}
        if (
            report.get("encrypted") is not True
            or enc.get("revision") != want["revision"]
            or enc.get("permissions") != want["permissions"]
            or enc.get("permission_flags") != expected_flags(want["permissions"])
        ):
            print(f"FAIL {name} inspect mismatch: {report}")
            failed += 1
            continue

        # 2) correct user password decrypts the content stream.
        user_pw = want["user_password"]
        args = [BIN, "text", str(src)]
        if user_pw:
            args += ["--password", user_pw]
        out = subprocess.run(args, capture_output=True, text=True)
        if out.returncode != 0 or want["text"] not in out.stdout:
            print(f"FAIL {name} text: rc={out.returncode} {out.stdout[:50]!r} {out.stderr.strip()}")
            failed += 1
            continue

        # 3) owner password also opens the document.
        owner_pw = want["owner_password"]
        if owner_pw:
            out = subprocess.run(
                [BIN, "text", str(src), "--password", owner_pw], capture_output=True, text=True
            )
            if out.returncode != 0 or want["text"] not in out.stdout:
                print(f"FAIL {name} owner password: {out.stderr.strip()}")
                failed += 1
                continue

        # 4) wrong password is rejected.
        bad = subprocess.run(
            [BIN, "text", str(src), "--password", "definitely-wrong"], capture_output=True, text=True
        )
        if bad.returncode == 0:
            print(f"FAIL {name} wrong password accepted")
            failed += 1
            continue

        # 5) edit + re-encrypt: rotate a page, keep encryption, reopen with password.
        with tempfile.TemporaryDirectory() as td:
            ops = Path(td) / "ops.json"
            ops.write_text('{"rotate":[90]}', encoding="utf-8")
            out = Path(td) / "out.pdf"
            edited = subprocess.run(
                [BIN, "edit", str(src), "--ops", str(ops), "-o", str(out), "--password", user_pw or owner_pw],
                capture_output=True, text=True,
            )
            if edited.returncode != 0:
                print(f"FAIL {name} edit re-encrypt: {edited.stderr.strip()}")
                failed += 1
                continue
            reopen = subprocess.run(
                [BIN, "info", str(out), "--password", user_pw or owner_pw],
                capture_output=True, text=True,
            )
            if reopen.returncode != 0 or "encrypted=true" not in reopen.stdout or "rotate=90" not in reopen.stdout:
                print(f"FAIL {name} reopen edited: {reopen.stdout.strip()} {reopen.stderr.strip()}")
                failed += 1
                continue
            if user_pw and owner_pw:
                locked = subprocess.run([BIN, "text", str(out)], capture_output=True, text=True)
                if locked.returncode == 0:
                    print(f"FAIL {name} edited output lost encryption")
                    failed += 1
                    continue
        checked += 1

    print(f"reverse pdf crypto: {checked}/30 verified, {failed} failures")
    return 1 if failed or checked != 30 else 0


if __name__ == "__main__":
    raise SystemExit(main())
