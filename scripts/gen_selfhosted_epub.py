#!/usr/bin/env python3
"""Generates 20 self-developed Chinese EPUB samples + golden.json (W-14).

EPUB 3 packages with two chapters each, self-authored content (no third-party
text). Output: corpus/selfhosted-epub/epub-XXX.epub and golden.json
"""
from __future__ import annotations

import json
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "selfhosted-epub"


def chapter_xhtml(title: str, body: str) -> str:
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>' + title + '</title></head>'
        '<body><h1>' + title + '</h1><p>' + body + '</p></body></html>'
    )


def build_epub(title: str, chapters: list[tuple[str, str]]) -> bytes:
    import io

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("mimetype", "application/epub+zip", compress_type=zipfile.ZIP_STORED)
        z.writestr(
            "META-INF/container.xml",
            '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
            '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
        )
        manifest = ['<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>']
        spine = []
        for i, (ctitle, body) in enumerate(chapters):
            z.writestr(f"OEBPS/chapter{i + 1}.xhtml", chapter_xhtml(ctitle, body))
            manifest.append(f'<item id="c{i + 1}" href="chapter{i + 1}.xhtml" media-type="application/xhtml+xml"/>')
            spine.append(f'<itemref idref="c{i + 1}"/>')
        nav = (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<nav xmlns="http://www.w3.org/1999/xhtml" epub:type="toc" xmlns:epub="http://www.idpf.org/2007/ops"><ol>'
            + "".join(f'<li><a href="chapter{i + 1}.xhtml">{c[0]}</a></li>' for i, c in enumerate(chapters))
            + "</ol></nav>"
        )
        z.writestr("OEBPS/nav.xhtml", nav)
        opf = (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
            '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
            f'<dc:identifier id="id">urn:pagella:epub:{title}</dc:identifier>'
            f'<dc:title>{title}</dc:title><dc:language>zh-CN</dc:language></metadata>'
            f'<manifest>{"".join(manifest)}</manifest><spine>{"".join(spine)}</spine></package>'
        )
        z.writestr("OEBPS/content.opf", opf)
    return buf.getvalue()


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    golden = {}
    manifest = json.loads((ROOT / "corpus" / "selfhosted" / "manifest.json").read_text())
    docx = [e for e in manifest["entries"] if e["format"] == "docx"][:20]
    for i, entry in enumerate(docx):
        case_id = f"epub-{i + 1:03d}"
        truth = json.loads((ROOT / "corpus" / "oracle" / f"{entry['sha256']}.json").read_text())
        title = truth["title"]
        paras = truth.get("paragraphs") or []
        chapters = []
        for j in range(2):
            ctitle = title if j == 0 else (paras[0] if paras else title)
            body = paras[j] if j < len(paras) else title
            chapters.append((ctitle, body))
        (OUT / f"{case_id}.epub").write_bytes(build_epub(title, chapters))
        golden[case_id] = {"title": title, "chapters": [c[0] for c in chapters]}
    (OUT / "golden.json").write_text(json.dumps(golden, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote 20 epub samples + golden.json to {OUT}")


if __name__ == "__main__":
    main()
