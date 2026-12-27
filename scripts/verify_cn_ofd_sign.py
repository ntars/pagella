#!/usr/bin/env python3
"""Verifies 20 positive and 6 negative OFD SM2 signature samples (X-05 / K-03)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGELLA_BIN", str(ROOT / "target" / "debug" / "pagella"))
SECRET = "07" * 32


def run(args: list[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run([BIN, *args], capture_output=True, text=True)


def rewrite_zip(src: Path, dst: Path, mutate) -> None:
    with zipfile.ZipFile(src) as zin, zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as zout:
        for item in zin.infolist():
            data = zin.read(item.filename)
            new_data = mutate(item.filename, data)
            zout.writestr(item, new_data)


def verify(path: Path) -> dict:
    proc = run(["ofd", "verify-sign", str(path)])
    if proc.returncode not in (0, 3):
        raise RuntimeError(proc.stderr.strip())
    return json.loads(proc.stdout)


def main() -> int:
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"][:20]
    failed = 0
    positives = negatives = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        signed_samples = []
        for index, entry in enumerate(docx):
            src = ROOT / "corpus" / entry["path"]
            ofd = tmp / f"base-{index}.ofd"
            signed = tmp / f"signed-{index}.ofd"
            r = run(["convert", str(src), "-o", str(ofd)])
            if r.returncode != 0:
                print(f"FAIL convert {entry['id']}: {r.stderr.strip()}")
                failed += 1
                continue
            r = run([
                "ofd", "sign", str(ofd), "-o", str(signed),
                "--secret", SECRET, "--time", "2026-12-28T00:00:00Z",
            ])
            if r.returncode != 0:
                print(f"FAIL sign {entry['id']}: {r.stderr.strip()}")
                failed += 1
                continue
            report = verify(signed)
            if report.get("valid") is True and report["signatures"][0]["status"] == "Valid":
                positives += 1
                signed_samples.append(signed)
            else:
                print(f"FAIL positive {entry['id']}: {report}")
                failed += 1

        # 6 negative cases derived from the first signed sample.
        if signed_samples:
            base = signed_samples[0]

            def tamper_document(name: str, data: bytes) -> bytes:
                if name.endswith("Document.xml"):
                    return data + b" "
                return data

            def tamper_value(name: str, data: bytes) -> bytes:
                if name.endswith("SignedValue.dat") and data:
                    return bytes([data[0] ^ 0xFF]) + data[1:]
                return data

            def tamper_digest(name: str, data: bytes) -> bytes:
                if name.endswith("Signature.xml"):
                    text = data.decode("utf-8")
                    marker = "<ofd:DigestValue>"
                    start = text.find(marker)
                    if start >= 0:
                        pos = start + len(marker)
                        text = text[:pos] + ("0" if text[pos] != "0" else "1") + text[pos + 1 :]
                    return text.encode("utf-8")
                return data

            def tamper_cert(name: str, data: bytes) -> bytes:
                if name.endswith("Seal.esl"):
                    return data.replace(b"<Cert>", b"<Cert>AAAA")
                return data

            def drop_value(name: str, data: bytes) -> bytes:
                return data

            def drop_signature(name: str, data: bytes) -> bytes:
                if name.endswith("Signature.xml"):
                    return (
                        b'<?xml version="1.0" encoding="UTF-8"?>'
                        b'<ofd:Signature xmlns:ofd="http://www.ofdspec.org/2016"/>'
                    )
                return data

            cases = [
                ("tampered-document", tamper_document),
                ("tampered-value", tamper_value),
                ("tampered-digest", tamper_digest),
                ("tampered-cert", tamper_cert),
                ("missing-signed-value", drop_value),
                ("empty-signature", drop_signature),
            ]
            for label, mutate in cases:
                bad = tmp / f"bad-{label}.ofd"
                if label == "missing-signed-value":
                    # Remove SignedValue.dat from the package entirely.
                    with zipfile.ZipFile(base) as zin, zipfile.ZipFile(bad, "w", zipfile.ZIP_DEFLATED) as zout:
                        for item in zin.infolist():
                            if item.filename.endswith("SignedValue.dat"):
                                continue
                            zout.writestr(item, zin.read(item.filename))
                else:
                    rewrite_zip(base, bad, mutate)
                try:
                    report = verify(bad)
                except Exception as error:
                    print(f"FAIL negative {label}: {error}")
                    failed += 1
                    continue
                status = report["signatures"][0]["status"] if report.get("signatures") else None
                if report.get("valid") is False and status != "Valid":
                    negatives += 1
                else:
                    print(f"FAIL negative {label}: expected invalid, got {report}")
                    failed += 1

    print(f"ofd sign verification: positives={positives}/20 negatives={negatives}/6 failures={failed}")
    return 1 if failed or positives != 20 or negatives != 6 else 0


if __name__ == "__main__":
    raise SystemExit(main())
