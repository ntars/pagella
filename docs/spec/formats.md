# 格式能力矩阵（Format Capability Matrix）

Pagella 各格式读/写/渲染/结构提取/逆向能力矩阵。`pagella convert` 的实际支持以本表为准。

| 格式 | 读 | 写 | 渲染 | 结构提取 | 逆向 | crate |
|------|----|----|------|----------|------|-------|
| DOCX | ✅ | ✅ | — | ✅ | — | pagella-docx |
| XLSX | ✅ | — | — | ✅ | — | pagella-xlsx |
| PPTX | ✅ | ✅ | — | ✅ | — | pagella-pptx |
| PDF | ✅ | ✅ | ✅ | ✅ | ✅（加密 R2–R6 部分） | pagella-pdf |
| OFD | ✅ | ✅（最小 OFD 1.1 包） | — | ✅ | ✅（签章结构） | pagella-ofd |
| EPUB | ✅ | ✅ | — | ✅ | — | pagella-epub |
| CAJ | — | — | — | — | — | planned |
| XLS | ✅ | — | — | ✅ | — | pagella-xls |
| DOC | ✅ | — | — | ✅ | — | pagella-doc |
| PPT | ✅ | — | — | ✅ | — | pagella-ppt |
| UOF | ✅ | — | — | ✅ | — | pagella-wps |
| WPS/ET/DPS | ✅（ZIP 变体） | — | — | ✅ | — | pagella-wps |
| MD | — | — | — | — | — | planned |
| HTML | — | — | — | — | — | planned |
| TXT | — | — | — | — | — | planned |
| JSON | ✅ | ✅ | — | ✅ | — | pagella-ir |

## 自研来源与边界

- 所有格式读入器/写出器全部自研（MIT、纯 Rust），无外部运行时依赖。
- CAJ 写出、WPS CFB 容器、CEB/CEBX/SEP 与 UOF 写出为后续 K-04/X-03/X-04 交付物。
