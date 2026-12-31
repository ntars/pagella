# 从 Word / WPS / LibreOffice 迁移（任务 → 命令）

> 面向「换软件发文件不炸、中文原生正确」的迁移映射。

| # | 常见痛点 / 原操作 | Pagella 命令 |
| --- | --- | --- |
| 1 | 批量把 docx 转 PDF（版式不变） | `pagella convert in.docx -o out.pdf` |
| 2 | 把 PDF 反读为 docx | `pagella convert in.pdf -o out.docx` |
| 3 | 看 PDF 页数/尺寸/是否加密 | `pagella info in.pdf --json` |
| 4 | 抽取 PDF 文本（带坐标） | `pagella text in.pdf --json` |
| 5 | 两版 PDF 的版式差异 | `pagella render a.pdf -o a/; pagella diff a/page-0001.png b/page-0001.png --json` |
| 6 | 给 PDF 加签名/时间戳 | `pagella sign in.pdf --cert cert --key key --timestamp ts.der -o out.pdf` |
| 7 | 给 OFD 盖章/验签 | `pagella ofd sign in.ofd -o out.ofd --secret <hex>` / `pagella ofd verify-sign out.ofd` |
| 8 | 公文按 GB/T 9704-2012 排版 | `pagella typeset --template <id> input.md -o out.pdf` |
| 9 | 扫描件 OCR 转 Markdown | `pagella ocr scan.png -o out.md` |
| 10 | 抽取电子发票字段 | `pagella invoice extract invoice.xml --json` |
| 11 | 抽取电子证照字段 | `pagella license extract license.xml --json` |
| 12 | 合并/拆分 PDF | `pagella merge a.pdf b.pdf -o out.pdf` / `pagella split in.pdf --pages 1-3 -o parts/` |
| 13 | 检查 PDF/A、PDF/UA、PDF/X | `pagella validate in.pdf --profile pdfa --json` |
| 14 | 计算文件 SM3 摘要 | `pagella gm sm3 file.bin` |
| 15 | 给 PDF 补充无障碍结构树 | `pagella tag in.pdf -o out.pdf --lang zh-CN` |
| 16 | 处理加密 PDF（已知口令） | `pagella text in.pdf --password '<pw>'` |
| 17 | 结构化改 PDF（元数据/旋转/表单） | `pagella edit in.pdf --ops ops.json -o out.pdf` |
| 18 | 生成离线可分发包 | `bash scripts/build_offline.sh` |
| 19 | 本地跑一个 HTTP 服务 | `pagella serve --port 8710` |
| 20 | 只做一次质量门禁自检 | `make ci` |
