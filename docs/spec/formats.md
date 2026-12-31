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

## XLSX 公式支持（MB-02）

`crates/pagella-xlsx/src/formula.rs` 支持（数值结果）：

- 算术/比较/括号/区域（`A1`、`A1:B3`、`+ - * / ^`、`= <> < > <= >=`，含递归求值与循环引用检测）；
- 函数（共 38 个）：`SUM`、`AVERAGE`、`COUNT`、`MAX`、`MIN`、`ROUND`、`IF`、`ABS`、`INT`、`MOD`、
  `ROUNDUP`、`ROUNDDOWN`、`TRUNC`、`SIGN`、`SQRT`、`POWER`、`EXP`、`LN`、`LOG10`、`PI`、
  `SIN`、`COS`、`TAN`、`DEGREES`、`RADIANS`、`AND`、`OR`、`NOT`、`MEDIAN`、`PRODUCT`、
  `FLOOR`、`CEILING`、`COUNTIF`、`SUMIF`、`AVERAGEIF`、`LARGE`、`SMALL`、`IF`（条件）；
- 条件函数（`COUNTIF`/`SUMIF`/`AVERAGEIF`）只接受数值条件（tokenizer 暂无字符串字面量），例如 `=COUNTIF(A1:A3,3)`；
- 非法输入返回 `FormulaError`（`Parse` / `Circular` / `Unknown`）；`SQRT(-1)`、`MOD(x,0)`、`LN(0)` 等产生错误。

## EPUB 渲染范围（W-14）

EPUB 仅转换为 IR / PDF 基础文本（章节按 spine 顺序），不做阅读器级 CSS 布局；
自研 EPUB 语料见 `corpus/selfhosted-epub/`（20 份，`scripts/verify_selfhosted_epub.py` 校验章节顺序）。
