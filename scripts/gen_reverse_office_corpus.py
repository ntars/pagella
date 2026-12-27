#!/usr/bin/env python3
"""Generates 30 self-authored binary Office samples (X-02):
10 `.xls` (BIFF8), 10 `.doc` (Word97 FIB+CLX), 10 `.ppt` (PowerPoint97 records),
all wrapped in self-written CFB containers. No external tools involved.
"""
from __future__ import annotations

import json
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "reverse" / "office"

END = 0xFFFFFFFE
FREE = 0xFFFFFFFF
FATSECT = 0xFFFFFFFD
SECTOR = 512


def cfb(streams: list[tuple[str, bytes]]) -> bytes:
    """Builds a minimal CFB with root + given streams (each padded >= 4096)."""
    padded = []
    for name, data in streams:
        data = data + b"\x00" * max(0, 4096 - len(data))
        sectors = (len(data) + SECTOR - 1) // SECTOR
        padded.append((name, data, sectors))

    # Sector 0: directory.
    dir_sector = bytearray(SECTOR)

    def dir_entry(offset: int, name: str, kind: int, start: int, size: int) -> None:
        encoded = name.encode("utf-16le")
        dir_sector[offset : offset + len(encoded)] = encoded
        struct.pack_into("<H", dir_sector, offset + 64, len(encoded) + 2)
        dir_sector[offset + 66] = kind
        struct.pack_into("<I", dir_sector, offset + 116, start)
        struct.pack_into("<Q", dir_sector, offset + 120, size)

    dir_entry(0, "Root Entry", 5, END, 0)
    stream_sectors: list[bytes] = []
    next_sector = 1
    fat: list[int] = [0] * 128
    fat[0] = END
    for index, (name, data, count) in enumerate(padded):
        start = next_sector
        dir_entry(128 * (index + 1), name, 2, start, len(data))
        for i in range(count):
            sector = start + i
            chunk = data[i * SECTOR : (i + 1) * SECTOR]
            stream_sectors.append(chunk.ljust(SECTOR, b"\x00"))
            fat[sector] = END if i + 1 == count else sector + 1
        next_sector += count
    fat_sector_index = next_sector
    fat[fat_sector_index] = FATSECT
    fat_sector = b"".join(struct.pack("<I", value) for value in fat)

    header = bytearray(512)
    header[0:8] = bytes([0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
    struct.pack_into("<H", header, 24, 0x3E)
    struct.pack_into("<H", header, 26, 3)
    struct.pack_into("<H", header, 28, 0xFFFE)
    struct.pack_into("<H", header, 30, 9)
    struct.pack_into("<H", header, 32, 6)
    struct.pack_into("<I", header, 44, 1)          # num FAT sectors
    struct.pack_into("<I", header, 48, 0)          # first dir sector
    struct.pack_into("<I", header, 56, 4096)       # mini cutoff
    struct.pack_into("<I", header, 60, END)        # first mini FAT
    struct.pack_into("<I", header, 64, 0)
    struct.pack_into("<I", header, 68, END)        # first DIFAT
    struct.pack_into("<I", header, 72, 0)
    struct.pack_into("<I", header, 76, fat_sector_index)
    for i in range(1, 109):
        struct.pack_into("<I", header, 76 + i * 4, FREE)
    return bytes(header) + bytes(dir_sector) + b"".join(stream_sectors) + fat_sector


def biff_record(opcode: int, data: bytes) -> bytes:
    return struct.pack("<HH", opcode, len(data)) + data


def make_xls(index: int) -> tuple[bytes, str]:
    title = f"\u5de5\u4f5c\u8868{index:02d}"
    header = "\u7f16\u53f7"
    value_text = f"\u9879\u76ee{index:02d}"
    number = 100.5 + index
    strings = [header, value_text, title]
    sst = bytearray()
    sst += struct.pack("<II", len(strings), len(strings))
    for text in strings:
        units = text.encode("utf-16le")
        sst += struct.pack("<HB", len(text), 1)
        sst += units
    stream = bytearray()
    stream += biff_record(0x0809, b"\x00\x06\x05\x00")
    stream += biff_record(0x00FC, bytes(sst))
    stream += biff_record(0x000A, b"")
    stream += biff_record(0x0809, b"\x00\x06\x10\x00")
    # Header row: A1 = 编号, B1 = title
    label_a1 = struct.pack("<HHHI", 0, 0, 0, 0)
    stream += biff_record(0x00FD, label_a1)
    label_b1 = struct.pack("<HHHI", 0, 1, 0, 2)
    stream += biff_record(0x00FD, label_b1)
    # Row 2: A2 = 项目NN, B2 = number
    label_a2 = struct.pack("<HHHI", 1, 0, 0, 1)
    stream += biff_record(0x00FD, label_a2)
    num_b2 = struct.pack("<HHH", 1, 1, 0) + struct.pack("<d", number)
    stream += biff_record(0x0203, num_b2)
    # RK integer cell C2 = index
    rk = (index << 2) | 0x02
    rk_c2 = struct.pack("<HHHI", 1, 2, 0, rk)
    stream += biff_record(0x027E, rk_c2)
    stream += biff_record(0x000A, b"")
    return cfb([("Workbook", bytes(stream))]), f"{header}\t{title}\t{value_text}\t{number:g}\t{index}"


def make_doc(index: int) -> tuple[bytes, str]:
    line1 = f"\u6587\u6863\u6807\u9898{index:02d}"
    line2 = f"Document body {index:02d} \u901a\u77e5\u62a5\u544a\u9884\u7b97\u6267\u884c"
    text = line1 + "\r" + line2 + "\r"
    encoded = text.encode("utf-16le")
    word = bytearray(0x300 + len(encoded) + 16)
    struct.pack_into("<H", word, 0, 0xA5EC)
    struct.pack_into("<H", word, 0x0A, 0x0200)  # uses 1Table
    clx_fc = 0x40
    table = bytearray(0x400)
    word[0x300 : 0x300 + len(encoded)] = encoded
    n = 1
    cp_end = len(text)
    clx = bytearray()
    clx.append(0x02)
    clx += struct.pack("<I", n * 12 + 4)
    clx += struct.pack("<I", 0) + struct.pack("<I", cp_end)
    clx += struct.pack("<H", 0)
    clx += struct.pack("<I", 0x300)
    clx += struct.pack("<H", 0)
    table[clx_fc : clx_fc + len(clx)] = clx
    struct.pack_into("<I", word, 0x01A2, clx_fc)
    struct.pack_into("<I", word, 0x01A6, len(clx))
    return cfb([("WordDocument", bytes(word)), ("1Table", bytes(table))]), f"{line1}{line2}"


def make_ppt(index: int) -> tuple[bytes, str]:
    text = f"\u4e2d\u539f\u80fd\u6e90\u96c6\u56e2\u57f9\u8bad\u8ba1\u5212{index:02d} \u7b2c\u4e8c\u7ae0\u8282\r\u6570\u91cf {index:02d}"

    def rec(ver_inst: int, rec_type: int, payload: bytes) -> bytes:
        return struct.pack("<HHI", ver_inst, rec_type, len(payload)) + payload

    utf16 = text.encode("utf-16le")
    atom = rec(0, 0x0FA0, utf16)
    container = rec(0xF, 0x03E8, atom)
    stream = container
    return cfb([("PowerPoint Document", stream)]), f"\u4e2d\u539f\u80fd\u6e90\u96c6\u56e2\u57f9\u8bad\u8ba1\u5212{index:02d} \u7b2c\u4e8c\u7ae0\u8282\u6570\u91cf {index:02d}"


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden: dict[str, dict[str, str]] = {"xls": {}, "doc": {}, "ppt": {}}
    for i in range(1, 11):
        data, text = make_xls(i)
        name = f"xls-{i:03d}.xls"
        (OUT / name).write_bytes(data)
        golden["xls"][name] = {"text": text}
        data, text = make_doc(i)
        name = f"doc-{i:03d}.doc"
        (OUT / name).write_bytes(data)
        golden["doc"][name] = {"text": text}
        data, text = make_ppt(i)
        name = f"ppt-{i:03d}.ppt"
        (OUT / name).write_bytes(data)
        golden["ppt"][name] = {"text": text}
    (OUT / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote 30 binary Office samples to {OUT}")


if __name__ == "__main__":
    main()
