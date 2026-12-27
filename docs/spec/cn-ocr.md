# 自研中文模板 OCR（W-04 / K-07）

## 设计选择（ADR：方案 A）
不引入任何外部模型/权重/字典：使用确定性笔画模板匹配识别自研合成扫描件。

- 字形模板：`pagella_understand::ocr_engine::glyph_template` 对每个 Unicode 字符用
  SHA-256(UTF-8) 派生 8 条横线 + 8 条竖线位置，叠加外框得到 20×20 位图；
  `scripts/gen_cn_ocr_corpus.py` 以相同算法渲染扫描件。
- 字符集：`crates/pagella-understand/src/ocr_engine/charset.rs`（346 字符，
  来自自研 DOCX 真值 + ASCII + 中文标点，由 `scripts/gen_ocr_charset.py` 生成）。
- 管线：Otsu 二值化 → 水平行投影 → 垂直字切分 → 18×18 内框归一化 → 汉明距离模板匹配 →
  `OcrPage` / `pagella.ocr/v1`。
- CLI：`pagella ocr scan.pdf|scan.png -o out.md [--json] [--vertical]`；`--vertical` 走右→左竖排列识别（`recognize_gray_vertical`）。PDF 无文本层时自动栅格化（72 dpi）走 OCR；
  有文本层时仍走原有文本抽取路径。

## 自研语料与门禁
- `corpus/cn/ocr/`：`scripts/gen_cn_ocr_corpus.py` 生成 20 页 PNG + 纯图像 PDF（无文本层，含扫描噪声与红章）+ `golden.json`。
- `python3 scripts/verify_ocr_selfhosted.py`：20 页横排 × 2 路径 + 10 页竖排 + 50 页 bulk 抽样，CER 0.0002（门禁 ≤ 0.03）；`--bulk-limit 0` 校验全部 500 页。
- `corpus/cn/ocr/bulk/`：`scripts/gen_cn_ocr_bulk.py` 生成 500 页合成扫描页（行抖动 ±1px、扫描噪声、红章），`golden_bulk.json` 真值。
- 限制：仅适用于自研模板字形；其他字体需相应模板集，模型推理（CRNN/CTC）列为后续工作。

## 红章区域检测

`pagella_understand::ocr_engine::detect_red_seals(rgb, w, h)` 用「红色主导（R≥150 且 R−max(G,B)>40）」像素做连通域标记，
返回面积 ≥20px 的红章外接框；CLI `ocr` 将其作为 `OcrBlockKind::Image { resource: Some("seal"), alt: Some("red seal") }` 附在页面块末尾，
在 `pagella.ocr/v1` JSON 中表现为 `{"kind":"image","alt":"red seal"}`。


## 扫描发票 → 字段抽取（K-07）

- `pagella_invoice::extract_from_text(text)` 解析 OCR 输出文本中的 `label：value` 行（发票号码/代码/日期/购买方/销售方/金额/税额/价税合计/校验码）。
- CLI `pagella invoice extract <png|pdf|xml|ofd> --json`：PNG 与无文本层 PDF 先走模板 OCR 再抽取字段。
- 语料：`scripts/gen_cn_ocr_invoice.py` 生成 `corpus/cn/ocr/invoice-00{1,2}.{png,pdf}` + `invoice_golden.json`；
  `scripts/verify_cn_ocr_invoice.py` 校验 2 页 × 2 路径，0 failures。
