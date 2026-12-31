# Examples / Workflows

可一键复跑的 CLI 工作流（每个 `.sh` 一个用例，退出 0 = 通过）。

```sh
python3 scripts/verify_examples.py
```

- `w01-info-json.sh` — info --json 打印 page 结构
- `w02-text-json.sh` — text --json 抽取文本 run
- `w03-render-png.sh` — render 单页 → PNG
- `w04-convert-docx-pdf.sh` — docx → pdf
- `w05-convert-xlsx-pdf.sh` — xlsx → pdf
- `w06-convert-epub-pdf.sh` — epub → pdf
- `w07-convert-caj-pdf.sh` — caj → pdf 并抽取文本
- `w08-convert-docx-ofd.sh` — docx → ofd（含 zip 包）
- `w09-math-latex.sh` — LaTeX 公式 → pdf
- `w10-typeset-gongwen.sh` — 公文模板排版（GB/T 9704-2012）
- `w11-ocr-png.sh` — OCR：扫描件 → Markdown
- `w12-ocr-vertical.sh` — OCR：竖排扫描件
- `w13-invoice-extract.sh` — 电子发票字段抽取
- `w14-license-extract.sh` — 电子证照字段抽取
- `w15-validate-pdfa.sh` — validate --profile pdfa
- `w16-interop-matrix.sh` — interop 交换矩阵（25 格）
- `w17-bench-smoke.sh` — bench smoke 基准
- `w18-sbom.sh` — sbom 生成 CycloneDX
- `w19-gm-sm3.sh` — 国密 SM3 摘要
- `w20-reverse-inspect.sh` — reverse inspect（加密 PDF）
- `w21-diff-render.sh` — render 两次 + diff（应无差异）
- `w22-merge-split.sh` — merge + split 往返
- `w23-ofd-sign-verify.sh` — OFD 签章 + 验签
- `w24-bench-scale.sh` — bench --suite scale（6 个 in-process 规模用例）
- `w25-json-error.sh` — `--json` 错误输出（E2 + 退出码 2）
