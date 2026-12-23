#!/usr/bin/env python3
"""Self-developed Chinese corpus generator for Pagella.

Generates deterministic DOCX/XLSX/PPTX fixtures from scratch (no third-party
templates or fonts), registers SHA-256 metadata and writes self-authored truth
files so regression checks do not depend on external office software.

Usage:
  python3 scripts/gen_selfhosted_corpus.py --root corpus --batch first
  python3 scripts/gen_selfhosted_corpus.py --root corpus --batch all
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import zipfile
from pathlib import Path

SURNAMES = ["张", "王", "李", "赵", "陈", "刘", "杨", "黄", "周", "吴"]
GIVEN = ["明", "华", "芳", "伟", "敏", "静", "强", "磊", "洋", "丽"]
ORGS = [
    "华信科技有限公司",
    "长风建设集团",
    "启明数字技术研究所",
    "东海贸易有限公司",
    "北辰文化传媒",
    "中原能源集团",
]
DEPTS = ["综合办公室", "财务部", "人力资源部", "技术研发中心", "市场部", "法务部"]
TOPICS = ["年度工作总结", "信息化建设方案", "设备采购合同", "项目立项报告", "培训计划安排", "预算执行情况"]
ITEMS = ["服务器", "办公桌椅", "打印设备", "网络交换机", "空调机组", "软件许可", "差旅服务", "维保服务"]


def esc(text: str) -> str:
    return (
        text.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
        .replace("'", "&apos;")
    )


def person(rng: random.Random) -> str:
    return rng.choice(SURNAMES) + rng.choice(GIVEN)


def org(rng: random.Random) -> str:
    return rng.choice(ORGS)


def zip_package(parts: dict[str, bytes]) -> bytes:
    import io
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, data in parts.items():
            info = zipfile.ZipInfo(name)
            info.date_time = (2026, 1, 1, 0, 0, 0)
            info.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(info, data)
    return buf.getvalue()


CONTENT_TYPES_DOCX = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="xml" ContentType="application/xml"/>'
    '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
    '</Types>'
)
ROOT_RELS = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
    '</Relationships>'
)


def docx_package(title: str, paragraphs: list[str], table: list[list[str]] | None = None) -> bytes:
    body = [f'<w:p><w:r><w:rPr><w:sz w:val="32"/></w:rPr><w:t>{esc(title)}</w:t></w:r></w:p>']
    for text in paragraphs:
        body.append(f'<w:p><w:r><w:t xml:space="preserve">{esc(text)}</w:t></w:r></w:p>')
    if table:
        rows = []
        for row in table:
            cells = "".join(
                f'<w:tc><w:tcPr><w:tcW w:w="2400" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{esc(c)}</w:t></w:r></w:p></w:tc>'
                for c in row
            )
            rows.append(f"<w:tr>{cells}</w:tr>")
        grid = "".join('<w:gridCol w:w="2400"/>' for _ in table[0])
        body.append(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>"
            + "".join(
                f'<w:{side} w:val="single" w:sz="4"/>'
                for side in ("top", "left", "bottom", "right", "insideH", "insideV")
            )
            + f"</w:tblBorders></w:tblPr><w:tblGrid>{grid}</w:tblGrid>{''.join(rows)}</w:tbl>"
        )
    xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        f'<w:body>{"".join(body)}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body>'
        '</w:document>'
    )
    return zip_package(
        {
            "[Content_Types].xml": CONTENT_TYPES_DOCX.encode(),
            "_rels/.rels": ROOT_RELS.encode(),
            "word/document.xml": xml.encode(),
        }
    )


def make_docx(rng: random.Random, category: str, index: int) -> tuple[bytes, dict]:
    title = f"{org(rng)}{rng.choice(TOPICS)}（{index:04d}）"
    paras: list[str] = []
    table = None
    if category == "公文":
        paras = [
            f"各部门：现将{rng.choice(TOPICS)}有关事项通知如下。",
            f"一、工作目标：围绕{org(rng)}年度重点任务，明确责任分工。",
            f"二、工作要求：请{department(rng)}于本月底前报送书面材料。",
            f"联系人：{person(rng)}，联系电话：010-{rng.randint(10000000, 99999999)}。",
            f"发文单位：{org(rng)}",
            "二〇二六年十二月二十三日",
        ]
    elif category == "学位论文":
        paras = [
            "摘要：本文研究中文文档结构化排版与版式还原方法。",
            "关键词：文档引擎；中文排版；版面分析；公式识别",
            "第一章 绪论：介绍研究背景、意义与国内外研究现状。",
            "第二章 相关工作：综述断行算法、表格还原与公式排版。",
            "第三章 方法设计：给出系统架构与关键算法描述。",
            "参考文献：[1] 中文文档排版规范。",
        ]
        table = [
            ["指标", "数值", "单位"],
            ["样本数量", str(200 + index % 50), "份"],
            ["准确率", f"{90 + index % 9}.5", "%"],
        ]
    else:
        paras = [
            f"甲方：{org(rng)}",
            f"乙方：{org(rng)}",
            f"根据《中华人民共和国民法典》及相关法律法规，双方就{rng.choice(TOPICS)}达成如下协议：",
            "第一条 标的物：详见附件清单，数量与规格以双方确认的书面文件为准。",
            "第二条 价款及支付方式：合同总价为人民币壹拾万元整，分期支付。",
            "第三条 违约责任：任一方违约应承担相应赔偿责任。",
        ]
        table = [
            ["序号", "货物名称", "数量", "金额"],
            ["1", rng.choice(ITEMS), str(rng.randint(1, 20)), str(rng.randint(1000, 90000))],
            ["2", rng.choice(ITEMS), str(rng.randint(1, 20)), str(rng.randint(1000, 90000))],
        ]
    return docx_package(title, paras, table), {
        "title": title,
        "paragraphs": paras,
        "table": table,
        "format": "docx",
        "category": category,
    }


def department(rng: random.Random) -> str:
    return rng.choice(DEPTS)


CONTENT_TYPES_XLSX = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="xml" ContentType="application/xml"/>'
    '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
    '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
    '</Types>'
)
XLSX_ROOT_RELS = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
    '</Relationships>'
)


def col_name(index: int) -> str:
    name = ""
    index += 1
    while index:
        index, rem = divmod(index - 1, 26)
        name = chr(65 + rem) + name
    return name


def xlsx_package(title: str, rows: list[list[object]]) -> bytes:
    sheet_rows = []
    for r_index, row in enumerate(rows, start=1):
        cells = []
        for c_index, value in enumerate(row):
            ref = f"{col_name(c_index)}{r_index}"
            if isinstance(value, str):
                cells.append(f'<c r="{ref}" t="inlineStr"><is><t>{esc(value)}</t></is></c>')
            else:
                cells.append(f'<c r="{ref}"><v>{value}</v></c>')
        sheet_rows.append(f'<row r="{r_index}">{"".join(cells)}</row>')
    sheet_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        f'<sheetData>{"".join(sheet_rows)}</sheetData></worksheet>'
    )
    workbook_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        f'<sheets><sheet name="{esc(title)}" sheetId="1" r:id="rId1"/></sheets></workbook>'
    )
    workbook_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
        '</Relationships>'
    )
    return zip_package(
        {
            "[Content_Types].xml": CONTENT_TYPES_XLSX.encode(),
            "_rels/.rels": XLSX_ROOT_RELS.encode(),
            "xl/workbook.xml": workbook_xml.encode(),
            "xl/_rels/workbook.xml.rels": workbook_rels.encode(),
            "xl/worksheets/sheet1.xml": sheet_xml.encode(),
        }
    )


def make_xlsx(rng: random.Random, category: str, index: int) -> tuple[bytes, dict]:
    title = f"{category}{index:04d}"
    if category == "财务报表":
        rows: list[list[object]] = [["项目", "本期金额", "上期金额"], ["营业收入", rng.randint(100000, 900000), rng.randint(100000, 900000)]]
        rows += [[rng.choice(ITEMS), rng.randint(1000, 50000), rng.randint(1000, 50000)] for _ in range(4)]
        rows.append(["合计", f"=SUM(B2:B{len(rows)})", f"=SUM(C2:C{len(rows)})"])
    elif category == "台账":
        rows = [["编号", "资产名称", "数量", "责任人", "状态"]]
        for i in range(1, 6):
            rows.append([f"A{i:03d}", rng.choice(ITEMS), rng.randint(1, 30), person(rng), rng.choice(["在用", "闲置", "维修"])])
    else:
        rows = [["科目", "预算数", "执行数", "执行率"]]
        for _ in range(5):
            budget = rng.randint(10, 200) * 1000
            actual = rng.randint(0, budget)
            rows.append([rng.choice(ITEMS), budget, actual, f"=C{len(rows) + 1}/B{len(rows) + 1}"])
    return xlsx_package(title, rows), {"title": title, "rows": rows, "format": "xlsx", "category": category}


def pptx_package(title: str, bullets: list[str]) -> bytes:
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>'
        '<Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/>'
        '<Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/>'
        '<Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>'
        '<Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>'
        '</Types>'
    )
    body_shapes = (
        f'<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>'
        f'<p:spPr><a:xfrm><a:off x="635000" y="635000"/><a:ext cx="7620000" cy="1270000"/></a:xfrm>'
        f'<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr>'
        f'<p:txBody><a:bodyPr wrap="square"/><a:lstStyle/><a:p><a:r><a:rPr lang="zh-CN" sz="3200"/><a:t>{esc(title)}</a:t></a:r></a:p></p:txBody></p:sp>'
        f'<p:sp><p:nvSpPr><p:cNvPr id="3" name="Body"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>'
        f'<p:spPr><a:xfrm><a:off x="635000" y="1905000"/><a:ext cx="7620000" cy="3810000"/></a:xfrm>'
        f'<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="square"/><a:lstStyle/>'
        + "".join(f'<a:p><a:r><a:rPr lang="zh-CN" sz="1800"/><a:t>{esc(b)}</a:t></a:r></a:p>' for b in bullets)
        + '</p:txBody></p:sp>'
    )
    slide = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
        'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">'
        '<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
        + body_shapes
        + '</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>'
    )
    presentation = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
        'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">'
        '<p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>'
        '<p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst>'
        '<p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>'
    )
    presentation_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/>'
        '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>'
        '</Relationships>'
    )
    slide_master = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
        'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">'
        '<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>'
        '<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" '
        'accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>'
        '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>'
    )
    slide_master_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>'
        '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/>'
        '</Relationships>'
    )
    slide_layout = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<p:sldLayout xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
        'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" type="blank">'
        '<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>'
        '<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>'
    )
    slide_layout_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/>'
        '</Relationships>'
    )
    theme = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Pagella">'
        '<a:themeElements><a:clrScheme name="Pagella">'
        '<a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1>'
        '<a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2>'
        '<a:accent1><a:srgbClr val="4F81BD"/></a:accent1><a:accent2><a:srgbClr val="C0504D"/></a:accent2>'
        '<a:accent3><a:srgbClr val="9BBB59"/></a:accent3><a:accent4><a:srgbClr val="8064A2"/></a:accent4>'
        '<a:accent5><a:srgbClr val="4BACC6"/></a:accent5><a:accent6><a:srgbClr val="F79646"/></a:accent6>'
        '<a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink></a:clrScheme>'
        '<a:fontScheme name="Pagella"><a:majorFont><a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont>'
        '<a:minorFont><a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme>'
        '<a:fmtScheme name="Pagella"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst>'
        '<a:lnStyleLst><a:ln w="9525" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst>'
        '<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>'
        '<a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme>'
        '</a:themeElements></a:theme>'
    )
    return zip_package(
        {
            "[Content_Types].xml": content_types.encode(),
            "_rels/.rels": ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>'
                            '</Relationships>').encode(),
            "ppt/presentation.xml": presentation.encode(),
            "ppt/_rels/presentation.xml.rels": presentation_rels.encode(),
            "ppt/slideMasters/slideMaster1.xml": slide_master.encode(),
            "ppt/slideMasters/_rels/slideMaster1.xml.rels": slide_master_rels.encode(),
            "ppt/slideLayouts/slideLayout1.xml": slide_layout.encode(),
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels": slide_layout_rels.encode(),
            "ppt/theme/theme1.xml": theme.encode(),
            "ppt/slides/slide1.xml": slide.encode(),
            "ppt/slides/_rels/slide1.xml.rels": ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>'
                '</Relationships>').encode(),
        }
    )


def make_pptx(rng: random.Random, category: str, index: int) -> tuple[bytes, dict]:
    title = f"{org(rng)}{category}（{index:04d}）"
    bullets = [
        f"汇报人：{person(rng)}",
        f"主题：{rng.choice(TOPICS)}",
        f"核心指标：完成率 {rng.randint(80, 100)}%",
        f"下一步计划：{rng.choice(['加强协作', '推进落地', '扩大试点', '优化流程'])}",
    ]
    return pptx_package(title, bullets), {"title": title, "bullets": bullets, "format": "pptx", "category": category}


BATCH_SPECS = {
    "first": {"docx": {"公文": 7, "学位论文": 7, "合同": 6}, "xlsx": {"财务报表": 6, "台账": 7, "预算与绩效": 7}, "pptx": {"汇报": 8, "培训课件": 6, "路演与宣传": 6}},
    "second": {"docx": {"公文": 70, "学位论文": 70, "合同": 60}, "xlsx": {"财务报表": 60, "台账": 70, "预算与绩效": 70}, "pptx": {"汇报": 80, "培训课件": 60, "路演与宣传": 60}},
    "third": {"docx": {"公文": 700, "学位论文": 700, "合同": 600}, "xlsx": {"财务报表": 600, "台账": 700, "预算与绩效": 700}, "pptx": {"汇报": 800, "培训课件": 600, "路演与宣传": 600}},
}


def generate_batch(root: Path, batch: str, seed: int, write_truth: bool) -> int:
    if batch == "all":
        specs = BATCH_SPECS
    else:
        specs = {batch: BATCH_SPECS[batch]}
    count = 0
    entries = []
    for batch_name, formats in specs.items():
        for fmt, categories in formats.items():
            seq = 0
            for category, amount in categories.items():
                for _i in range(1, amount + 1):
                    seq += 1
                    case_index = {"first": seq, "second": 1000 + seq, "third": 10000 + seq}[batch_name]
                    rng = random.Random(seed + case_index * 7919 + len(category))
                    if fmt == "docx":
                        data, truth = make_docx(rng, category, case_index)
                        ext = "docx"
                    elif fmt == "xlsx":
                        data, truth = make_xlsx(rng, category, case_index)
                        ext = "xlsx"
                    else:
                        data, truth = make_pptx(rng, category, case_index)
                        ext = "pptx"
                    rel = f"selfhosted/files/{batch_name}/{fmt}/{category}/{fmt}-{case_index:05d}.{ext}"
                    path = root / rel
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(data)
                    sha = hashlib.sha256(data).hexdigest()
                    case_id = f"selfhosted-{batch_name}-{fmt}-{case_index:05d}"
                    entries.append(
                        {
                            "id": case_id,
                            "path": rel,
                            "sha256": sha,
                            "bytes": len(data),
                            "format": fmt,
                            "category": f"selfhosted-{category}",
                            "lang": "zh",
                            "source_id": "pagella-selfhosted-generator",
                            "source_url": "selfhosted://pagella-generator/v1",
                            "license": "MIT",
                            "redistributable": True,
                            "purpose": "self-developed Chinese document regression fixture",
                            "notes": f"batch={batch_name} category={category} generated by scripts/gen_selfhosted_corpus.py",
                        }
                    )
                    truth["case_id"] = case_id
                    truth["batch"] = batch_name
                    if write_truth:
                        truth_dir = root / "oracle"
                        truth_dir.mkdir(parents=True, exist_ok=True)
                        (truth_dir / f"{sha}.json").write_text(
                            json.dumps(truth, ensure_ascii=False, indent=2, sort_keys=True) + "\n"
                        )
                    count += 1
    if batch == "all":
        manifest_path = root / "selfhosted" / "manifest.json"
        old = []
        if manifest_path.exists():
            try:
                old = json.loads(manifest_path.read_text()).get("entries", [])
            except Exception:
                old = []
        # merge by id
        merged = {e["id"]: e for e in old}
        for e in entries:
            merged[e["id"]] = e
        entries = sorted(merged.values(), key=lambda e: e["id"])
    else:
        manifest_path = root / "selfhosted" / "manifest.json"
        old = []
        if manifest_path.exists():
            try:
                old = json.loads(manifest_path.read_text()).get("entries", [])
            except Exception:
                old = []
        merged = {e["id"]: e for e in old if f"-{batch}-" not in e["id"]}
        for e in entries:
            merged[e["id"]] = e
        entries = sorted(merged.values(), key=lambda e: e["id"])
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    manifest_path.write_text(
        json.dumps(
            {
                "schema": "pagella.corpus/v1",
                "generated_at": "2026-12-23T00:00:00Z",
                "entries": entries,
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n"
    )
    return count


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default="corpus")
    parser.add_argument("--batch", default="first", choices=["first", "second", "third", "all"])
    parser.add_argument("--seed", type=int, default=20261223)
    parser.add_argument("--no-truth", action="store_true")
    args = parser.parse_args()
    root = Path(args.root)
    count = generate_batch(root, args.batch, args.seed, not args.no_truth)
    print(f"generated {count} self-hosted fixtures under {root / 'selfhosted'}")


if __name__ == "__main__":
    main()
