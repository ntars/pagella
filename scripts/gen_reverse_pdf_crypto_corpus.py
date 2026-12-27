#!/usr/bin/env python3
"""Generates 30 self-authored encrypted PDF samples (X-01).

Covers R2/R3/R4/R5/R6 with user/owner password and permission combinations.
Encryption uses the published PDF Standard security handler algorithms:
MD5/RC4/AES-128-CBC (R2–R4) and SHA-256/384/512 + AES-256 (R5/R6).
The resulting files are self-authored synthetic fixtures (no third-party PDFs).
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

from Crypto.Cipher import AES

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "reverse" / "pdf"
PADDING = bytes.fromhex(
    "28BF4E5E4E758A4164004E56FFFA0108"
    "2E2E00B6D0683E802F0CA9FE6453697A"
)
USER16 = "user-password-01"
OWNER16 = "owner-password1"


def rc4(key: bytes, data: bytes) -> bytes:
    state = list(range(256))
    j = 0
    for i in range(256):
        j = (j + state[i] + key[i % len(key)]) & 0xFF
        state[i], state[j] = state[j], state[i]
    out = bytearray()
    i = j = 0
    for byte in data:
        i = (i + 1) & 0xFF
        j = (j + state[i]) & 0xFF
        state[i], state[j] = state[j], state[i]
        out.append(byte ^ state[(state[i] + state[j]) & 0xFF])
    return bytes(out)


def pad_pw(pw: bytes) -> bytes:
    return (pw + PADDING)[:32]


def compute_owner_key(owner_pw: bytes, r: int, n: int) -> bytes:
    digest = hashlib.md5(pad_pw(owner_pw)).digest()
    if r >= 3:
        for _ in range(50):
            digest = hashlib.md5(digest).digest()
    return digest[:n]


def make_o(padded_user: bytes, owner_pw: bytes, r: int, n: int) -> bytes:
    key = compute_owner_key(owner_pw, r, n)
    data = padded_user
    if r == 2:
        return rc4(key, data)
    for i in range(20):
        round_key = bytes(b ^ i for b in key)
        data = rc4(round_key, data)
    return data


def compute_file_key(padded_user: bytes, o: bytes, p: int, id0: bytes, r: int, n: int) -> bytes:
    digest = hashlib.md5(
        padded_user + o + (p & 0xFFFFFFFF).to_bytes(4, "little") + id0
    ).digest()
    if r >= 3:
        for _ in range(50):
            digest = hashlib.md5(digest[:n]).digest()
    return digest[:n]


def make_u(file_key: bytes, r: int, id0: bytes) -> bytes:
    if r == 2:
        return rc4(file_key, PADDING)
    value = hashlib.md5(PADDING + id0).digest()
    value = rc4(file_key, value)
    for i in range(1, 20):
        round_key = bytes(b ^ i for b in file_key)
        value = rc4(round_key, value)
    return value + b"\x00" * 16


def object_key(file_key: bytes, obj: int, gen: int, r: int, aes: bool) -> bytes:
    n = len(file_key)
    data = file_key + obj.to_bytes(3, "little") + gen.to_bytes(2, "little")
    if aes and r >= 4:
        data += b"sAlT"
    digest = hashlib.md5(data).digest()
    return digest[: min(n + 5, 16)]


def encrypt_stream(data: bytes, method: str, file_key: bytes, obj: int, gen: int, r: int) -> bytes:
    if method == "rc4":
        key = object_key(file_key, obj, gen, r, aes=False)
        return rc4(key, data)
    if method == "aes128":
        key = object_key(file_key, obj, gen, r, aes=True)
        iv = bytes.fromhex("00112233445566778899aabbccddeeff")
        pad = 16 - (len(data) % 16)
        padded = data + bytes([pad]) * pad
        cipher = AES.new(key, AES.MODE_CBC, iv)
        return iv + cipher.encrypt(padded)
    # aes256
    iv = bytes.fromhex("ffeeddccbbaa99887766554433221100")
    pad = 16 - (len(data) % 16)
    padded = data + bytes([pad]) * pad
    cipher = AES.new(file_key, AES.MODE_CBC, iv)
    return iv + cipher.encrypt(padded)


def hash_r6(password: bytes, salt: bytes, extra: bytes) -> bytes:
    data = password + salt + extra
    key = hashlib.sha256(data).digest()
    encrypted = b""
    round_index = 0
    while True:
        if round_index >= 64 and encrypted and encrypted[-1] <= round_index - 32:
            break
        unit = password + key + extra
        block = unit * 64
        if len(block) % 16 != 0:
            break
        cipher = AES.new(key[:16], AES.MODE_CBC, key[16:32])
        encrypted = cipher.encrypt(block)
        total = sum(encrypted[:16]) % 3
        if total == 0:
            key = hashlib.sha256(encrypted).digest()
        elif total == 1:
            key = hashlib.sha384(encrypted).digest()
        else:
            key = hashlib.sha512(encrypted).digest()
        round_index += 1
    return key[:32]


def hash_r5(password: bytes, salt: bytes, extra: bytes) -> bytes:
    return hashlib.sha256(password + salt + extra).digest()


def aes256_zero_iv_cbc_encrypt(key: bytes, data: bytes) -> bytes:
    cipher = AES.new(key, AES.MODE_CBC, bytes(16))
    return cipher.encrypt(data)


def build_pdf(
    r: int,
    user_pw: str,
    owner_pw: str,
    permissions: int,
    id0: bytes,
    body_text: str,
    variant: int,
) -> bytes:
    v = {2: 1, 3: 2, 4: 4, 5: 5, 6: 5}[r]
    length = {2: 40, 3: 128, 4: 128, 5: 256, 6: 256}[r]
    n = length // 8

    padded_user = pad_pw(user_pw.encode())
    o = make_o(padded_user, owner_pw.encode(), r, n)
    p = permissions
    file_key = compute_file_key(padded_user, o, p, id0, r, n)
    u = make_u(file_key, r, id0)

    content_plain = (
        f"BT /F1 24 Tf 72 720 Td ({body_text}) Tj ET\n".encode()
    )
    method = "rc4"
    if r == 4:
        method = "aes128"
    elif r >= 5:
        method = "aes256"
    empty_file_key = b"\x00" * 32
    if r >= 5:
        # file key for R5/R6 is random 32 bytes; derive U/O/UE/OE from it.
        file_key = hashlib.sha256(id0 + bytes([variant, r])).digest()
        u_salt_val = hashlib.sha256(id0 + b"uval" + bytes([variant])).digest()[:8]
        u_salt_key = hashlib.sha256(id0 + b"ukey" + bytes([variant])).digest()[:8]
        if r == 6:
            u_hash = hash_r6(user_pw.encode(), u_salt_val, b"")[:32]
            u_key_hash = hash_r6(user_pw.encode(), u_salt_key, b"")[:32]
        else:
            u_hash = hash_r5(user_pw.encode(), u_salt_val, b"")[:32]
            u_key_hash = hash_r5(user_pw.encode(), u_salt_key, b"")[:32]
        u = u_hash + u_salt_val + u_salt_key
        ue = aes256_zero_iv_cbc_encrypt(u_key_hash, file_key)

        o_salt_val = hashlib.sha256(id0 + b"oval" + bytes([variant])).digest()[:8]
        o_salt_key = hashlib.sha256(id0 + b"okey" + bytes([variant])).digest()[:8]
        if r == 6:
            o_hash = hash_r6(owner_pw.encode(), o_salt_val, u)[:32]
            o_key_hash = hash_r6(owner_pw.encode(), o_salt_key, u)[:32]
        else:
            o_hash = hash_r5(owner_pw.encode(), o_salt_val, u)[:32]
            o_key_hash = hash_r5(owner_pw.encode(), o_salt_key, u)[:32]
        o = o_hash + o_salt_val + o_salt_key
        oe = aes256_zero_iv_cbc_encrypt(o_key_hash, file_key)
        perms = (
            (p & 0xFFFFFFFF).to_bytes(4, "little")
            + b"\xff\xff\xff\xff"
            + (b"T" if True else b"F")
            + b"adb"
            + id0[:4]
        )
    else:
        o = make_o(padded_user, owner_pw.encode(), r, n)
        file_key = compute_file_key(padded_user, o, p, id0, r, n)
        u = make_u(file_key, r, id0)
        ue = oe = perms = None
        empty_file_key = file_key

    stream = encrypt_stream(content_plain, method, file_key, 5, 0, r)
    str_key = file_key

    objects = {}
    objects[1] = b"<< /Type /Catalog /Pages 2 0 R >>"
    objects[2] = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"
    objects[3] = (
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] "
        b"/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
    )
    objects[4] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"
    objects[5] = b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream"

    if r >= 5:
        enc_entries = [
            b"/Filter /Standard",
            b"/V 5",
            b"/R %d" % r,
            b"/Length 256",
            b"/O <" + o.hex().encode() + b">",
            b"/U <" + u.hex().encode() + b">",
            b"/OE <" + oe.hex().encode() + b">",
            b"/UE <" + ue.hex().encode() + b">",
            b"/Perms <" + perms.hex().encode() + b">",
            b"/P %d" % p,
            b"/CF << /StdCF << /CFM /AESV3 /Length 32 >> >>",
            b"/StmF /StdCF",
            b"/StrF /StdCF",
            b"/EncryptMetadata true",
        ]
        if r == 5:
            # V5/R5 uses CFM AESV3, reader treats v>=5 as AES256 regardless.
            pass
    elif r == 4:
        enc_entries = [
            b"/Filter /Standard",
            b"/V 4",
            b"/R 4",
            b"/Length 128",
            b"/O <" + o.hex().encode() + b">",
            b"/U <" + u.hex().encode() + b">",
            b"/P %d" % p,
            b"/CF << /StdCF << /CFM /AESV2 /Length 16 >> >>",
            b"/StmF /StdCF",
            b"/StrF /StdCF",
            b"/EncryptMetadata true",
        ]
    else:
        enc_entries = [
            b"/Filter /Standard",
            b"/V %d" % v,
            b"/R %d" % r,
            b"/Length %d" % length,
            b"/O <" + o.hex().encode() + b">",
            b"/U <" + u.hex().encode() + b">",
            b"/P %d" % p,
        ]
    objects[6] = b"<< " + b" ".join(enc_entries) + b" >>"

    # Encrypted metadata string object (decrypted via StrF).
    title_text = f"Title {variant}".encode()
    if r >= 5:
        title_enc = encrypt_stream(title_text, "aes256", file_key, 7, 0, r)
    elif r == 4:
        title_enc = encrypt_stream(title_text, "aes128", file_key, 7, 0, r)
    else:
        title_enc = encrypt_stream(title_text, "rc4", file_key, 7, 0, r)
    objects[7] = b"<< /Title <" + title_enc.hex().encode() + b"> >>"

    out = bytearray()
    out += b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    for num in sorted(objects):
        offsets[num] = len(out)
        out += b"%d 0 obj\n" % num + objects[num] + b"\nendobj\n"
    xref_offset = len(out)
    out += b"xref\n0 %d\n" % (len(objects) + 1)
    out += b"0000000000 65535 f \n"
    for num in range(1, len(objects) + 1):
        out += b"%010d 00000 n \n" % offsets[num]
    out += (
        b"trailer\n<< /Size %d /Root 1 0 R /Encrypt 6 0 R /Info 7 0 R /ID [<%s> <%s>] >>\n"
        % (len(objects) + 1, id0.hex().encode(), id0.hex().encode())
    )
    out += b"startxref\n%d\n%%%%EOF\n" % xref_offset
    return bytes(out)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden = {}
    combos = [
        ("", "", -4),
        (USER16, OWNER16, -4),
        ("", OWNER16, -3904),
        (USER16, "", -3904),
        (USER16, OWNER16, -44),
        ("", "", -3904),
    ]
    index = 0
    for r in (2, 3, 4, 5, 6):
        for user_pw, owner_pw, perm in combos:
            index += 1
            case_id = f"enc-r{r}-{index:02d}"
            id0 = hashlib.sha256(case_id.encode()).digest()[:16]
            body_text = f"Encrypted sample {index:02d} R{r}"
            data = build_pdf(r, user_pw, owner_pw, perm, id0, body_text, index)
            path = OUT / f"{case_id}.pdf"
            path.write_bytes(data)
            golden[path.name] = {
                "revision": r,
                "user_password": user_pw,
                "owner_password": owner_pw,
                "permissions": perm,
                "text": body_text,
            }
    (OUT / "golden.json").write_text(
        json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(golden)} encrypted PDF samples to {OUT}")


if __name__ == "__main__":
    main()
