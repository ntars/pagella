# 错误码与退出码总表

## CLI 退出码（`crates/pagella-cli/src/error.rs`）

| 退出码 | 含义 |
|--------|------|
| 0 | 成功 |
| 1 | 运行时错误 |
| 2 | 用法/参数错误 |
| 3 | 校验/门禁失败 |

## 校验 profile 与 issue code

| profile | 说明 | 典型 code |
|---------|------|-----------|
| `basic` | 结构自检 | `structure.root_missing`、`structure.pages` |
| `pdfa` | PDF/A 结构/XMP | `pdfa.output_intent_profile`、`pdfa.xmp` |
| `pdfua` | PDF/UA 标签 | `pdfua.tabs`、`pdfua.parent_tree` |
| `signature` | PAdES RSA CMS 验签 | `signature.cms`、`signature.missing` |
| `gm` | SM2/SM3 GM CMS 验签 | `signature.gm`、`signature.cms` |

## 各 crate 错误类型

| crate | 错误类型 |
|-------|----------|
| pagella-pdf | `PdfError` |
| pagella-docx | `DocxError` |
| pagella-xlsx | `XlsxError` |
| pagella-pptx | `PptxError` |
| pagella-epub | `EpubError` |
| pagella-ofd | `OfdError` |
| pagella-write | `WriteError` |
| pagella-gm | `Sm2Error` / `GmCmsError` |
| pagella-tsa | `TsaError` |
| pagella-encoding | `Gb18030Error` |
| pagella-integration | `OracleError` |

## 自研来源与边界

- 错误码为本项目自研约定，不引用外部错误码表。
