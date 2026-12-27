#!/usr/bin/env python3
"""Generates 40 self-authored Chinese proprietary format samples (X-03):
10 UOF 2.0, 10 WPS (.wps/.et/.dps zip+CFB), 10 CEB/CEBX, 10 SEP.
Formats use self-authored synthetic containers as documented in docs/reverse-formats.md.
"""
from __future__ import annotations

import json
import struct
import zipfile
import zlib
from io import BytesIO
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "reverse" / "cn-proprietary"

END = 0xFFFFFFFE
FREE = 0xFFFFFFFF
FATSECT = 0xFFFFFFFD
SECTOR = 512


def cfb(streams: list[tuple[str, bytes]]) -> bytes:
    padded = []
    for name, data in streams:
        data = data + b"\x00" * max(0, 4096 - len(data))
        padded.append((name, data, (len(data) + SECTOR - 1) // SECTOR))
    dir_sector = bytearray(SECTOR)

    def entry(offset: int, name: str, kind: int, start: int, size: int) -> None:
        encoded = name.encode("utf-16le")
        dir_sector[offset : offset + len(encoded)] = encoded
        struct.pack_into("<H", dir_sector, offset + 64, len(encoded) + 2)
        dir_sector[offset + 66] = kind
        struct.pack_into("<I", dir_sector, offset + 116, start)
        struct.pack_into("<Q", dir_sector, offset + 120, size)

    entry(0, "Root Entry", 5, END, 0)
    fat = [0] * 128
    fat[0] = END
    next_sector = 1
    sectors = []
    for i, (name, data, count) in enumerate(padded):
        entry(128 * (i + 1), name, 2, next_sector, len(data))
        for j in range(count):
            sector = next_sector + j
            sectors.append(data[j * SECTOR : (j + 1) * SECTOR].ljust(SECTOR, b"\x00"))
            fat[sector] = END if j + 1 == count else sector + 1
        next_sector += count
    fat_index = next_sector
    fat[fat_index] = FATSECT
    header = bytearray(512)
    header[0:8] = bytes([0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
    struct.pack_into("<H", header, 24, 0x3E)
    struct.pack_into("<H", header, 26, 3)
    struct.pack_into("<H", header, 28, 0xFFFE)
    struct.pack_into("<H", header, 30, 9)
    struct.pack_into("<H", header, 32, 6)
    struct.pack_into("<I", header, 44, 1)
    struct.pack_into("<I", header, 48, 0)
    struct.pack_into("<I", header, 56, 4096)
    struct.pack_into("<I", header, 60, END)
    struct.pack_into("<I", header, 68, END)
    struct.pack_into("<I", header, 76, fat_index)
    for i in range(1, 109):
        struct.pack_into("<I", header, 76 + i * 4, FREE)
    fat_bytes = b"".join(struct.pack("<I", value) for value in fat)
    return bytes(header) + bytes(dir_sector) + b"".join(sectors) + fat_bytes


def uof_bytes(paragraphs: list[str]) -> bytes:
    body = "".join(f"<uof:Paragraph><uof:Text>{p}</uof:Text></uof:Paragraph>" for p in paragraphs)
    content = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        f'<uof:UOF xmlns:uof="urn:uof"><uof:Content>{body}</uof:Content></uof:UOF>'
    )
    buffer = BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("content.xml", content)
    return buffer.getvalue()


def ceb_bytes(magic: bytes, text: str) -> bytes:
    payload = zlib.compress(text.encode("utf-8"))
    header = magic + struct.pack("<HHIII", 1, 1, 1, 20, len(payload))
    return header + payload


def sep_bytes(text: str) -> bytes:
    payload = zlib.compress(text.encode("utf-8"))
    return b"SEP1" + struct.pack("<HHI", 1, 1, len(payload)) + payload


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden: dict[str, dict[str, object]] = {}
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"]
    for i in range(10):
        truth = json.loads(
            (ROOT / "corpus" / "oracle" / f"{docx[i]['sha256']}.json").read_text()
        )
        paragraphs = [truth["title"], *(truth.get("paragraphs") or [])[:2]]
        text = "\n".join(paragraphs)

        name = f"uof-{i + 1:03d}.uof"
        (OUT / name).write_bytes(uof_bytes(paragraphs))
        golden[name] = {"kind": "uof", "paragraphs": paragraphs}

        ext = ["wps", "et", "dps"][i % 3]
        name = f"wps-{i + 1:03d}.{ext}"
        if i % 2 == 0:
            (OUT / name).write_bytes(uof_bytes(paragraphs))
        else:
            (OUT / name).write_bytes(cfb([("WpsText", text.encode("utf-8"))]))
        golden[name] = {"kind": "wps", "paragraphs": paragraphs}

        magic = b"CEB1" if i % 2 == 0 else b"CEBX"
        ext = "ceb" if i % 2 == 0 else "cebx"
        name = f"ceb-{i + 1:03d}.{ext}"
        (OUT / name).write_bytes(ceb_bytes(magic, text))
        golden[name] = {"kind": "ceb", "paragraphs": paragraphs}

        name = f"sep-{i + 1:03d}.sep"
        (OUT / name).write_bytes(sep_bytes(text))
        golden[name] = {"kind": "sep", "paragraphs": paragraphs}

    (OUT / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(golden)} cn-proprietary samples to {OUT}")


if __name__ == "__main__":
    main()
