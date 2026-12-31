# CLI 契约（`pagella` 命令行）

> 适用版本：1.0.0（2026-12-31）。真源：`crates/pagella-cli/src/help.rs`、`crates/pagella-cli/src/main.rs`。

## 1. 通用约定

- 单二进制 `pagella`；`pagella --version`、`pagella --help`、`pagella help <cmd>`。
- 选项形式：`--long value` 或位置参数；未知选项 / 缺值 / 非法值 → 退出码 **2**（usage）。
- `--json` 输出单行/多行 JSON（`pagella.<cmd>/v1`），字段见各命令说明。
- 路径不存在 / 解析失败 / 口令错误 / 写失败 → 退出码 **1**（runtime）。
- `validate` 不通过 → 退出码 **3**（validation）。

## 2. 退出码

| 码 | 名称 | 含义 |
| --- | --- | --- |
| 0 | success | 成功 |
| 1 | runtime | 运行时错误（IO、解析、口令、写文件） |
| 2 | usage | 用法错误（未知选项、缺参数、非法值、不支持的格式） |
| 3 | validation | `validate` 判定不通过 |

## 3. 命令表（27）

| 命令 | 用途 | 关键选项 | `--json` schema |
| --- | --- | --- | --- |
| `render` | PDF → PNG/raw/jpeg | `-o <dir>` `--dpi` `--page` `--format` `--password` `--halftone` | — |
| `info` | PDF 元信息 | `--json` `--password` | `pagella.info/v1` |
| `text` | 抽取文本 run + 坐标 | `--json` `--page` `--password` | `pagella.text/v1` |
| `diff` | 两 PNG 比较 | `--regions` `--heatmap` `--mask` `--json` `--region-gap` | `pagella.diff/v1` |
| `convert` | 格式互转（单文件或批处理） | `-o <file>` / `-o <dir>` `--jobs N` `--font <ttf\|otf>` `--list [--json]` | `pagella.convert-matrix/v1` |
| `math` | LaTeX/OMML 公式 → PDF | `-o <pdf>` `--math latex\|omml` | — |
| `ocr` | 扫描件 OCR | `-o <md\|json>` `--lang` `--coordinates` `--vertical` `--json` | `pagella.ocr/v1` |
| `edit` | PDF 结构化编辑 | `--ops <json>` `-o` `--password` `--reflow` | — |
| `sign` | PAdES/国密签名 | `--cert` `--key` `--digest` `--pss` `--gm` `--ecdsa` `--timestamp` `-o` | — |
| `tag` | PDF/UA 结构树 | `-o` `--lang` `--line-tolerance` | — |
| `forms` | AcroForm 字段 | `list [--json]` / `fill --set <name>=<value> -o <pdf>` | `pagella.forms/v1` |
| `validate` | 合规校验 | `--profile <pdfa\|pdfua\|pdfx\|signature\|gm\|gongwen\|ofd11>` `--json` | `pagella.validate/v1` |
| `merge` | 合并 PDF | `-o <pdf>` `--password` | — |
| `split` | 拆分 PDF | `--pages 1-3,5` `-o <dir>` `--password` | — |
| `models` | 本地模型权重 | `pull/verify/inspect <name>` `--manifest` `--cache-dir` `--source` | — |
| `bench` | 基准 | `--suite <name>` `--list` `--json` | `pagella.bench/v1` |
| `oracle` | 判据套件 | `list` `run --suite` `--cases <dir>` `--adapter <script>` `--golden <dir>` `verify --case` `--json` | `pagella-oracle/report@1` |
| `sbom` | CycloneDX SBOM | `--lock` `-o` | CycloneDX JSON |
| `typeset` | 公文排版 | `--template <id>` `<in.md>` `-o <pdf>` | — |
| `reverse` | 逆向检视 | `inspect <file>` | `pagella.reverse/v1` |
| `license` | 电子证照字段 | `extract <file>` `--json` | `pagella.license/v1` |
| `invoice` | 发票字段 | `extract <file>` `--json` | `pagella.invoice/v1` |
| `interop` | 交换矩阵 | `--matrix` `--json` | `pagella-oracle/diff@1` |
| `gm` | SM3/SM2/RFC3161 | `sm3` `sm2-keygen` `sm2-sign` `sm2-verify` `tsa-parse` | `pagella.tsa/v1` |
| `ofd` | OFD 签章 | `sign` `verify-sign` `--secret` `--seam` | `pagella.ofd-sign/v1` |
| `serve` | 本地 HTTP 服务 | `--port` `--token` | HTTP/JSON + `/mcp` |
| `help` | 命令帮助 | `help <cmd>` | — |

## 4. 已知 JSON schema 名称

`pagella.info/v1`、`pagella.text/v1`、`pagella.diff/v1`、`pagella.convert-matrix/v1`、`pagella.validate/v1`、
`pagella.ocr/v1`、`pagella.reverse/v1`、`pagella.bench/v1`、`pagella.ofd-sign/v1`、`pagella.tsa/v1`、`pagella.forms/v1`、
`pagella.compliance/v1`、`pagella-oracle/report@1`、`pagella-oracle/diff@1`。

## 5. 帮助与补全

- 每个命令：`pagella help <cmd>` / `pagella <cmd> --help`。
- Shell 补全：`docs/completions/pagella.{bash,zsh,fish}`（`bash scripts/gen_completions.sh --check` 校验最新）。
- man 页：`docs/man/pagella.1`（`mandoc docs/man/pagella.1` 可渲染）。

## 6. `--json` 错误输出

带 `--json` 的调用失败时，stdout 输出单行 JSON，退出码不变（1/2/3）：

```json
{"error":{"code":"E2","file":null,"message":"`bench` requires `--suite <name>`"}}
```

- `code` = `E` + 退出码（`E1` runtime、`E2` usage、`E3` validation）；
- 非 `--json` 时仍走 stderr 文本（usage 错误附带顶层帮助）。

## 7. 帮助与示例

每个命令的 `pagella help <cmd>` 都带 `EXAMPLES:` 段（≥2 条真实用法，随 `help.rs` 的 `CommandSpec.examples` 维护；
`help::tests::every_command_has_at_least_two_examples` 断言）。

## 8. 批处理（convert）

```sh
pagella convert a.docx b.xlsx c.pptx -o outdir/ --jobs 4
```

- 2 个及以上位置参数 → 批处理；`-o` 为目标目录（不存在则创建）；
- 每个输入写 `<outdir>/<stem>.pdf`；`--jobs N`（≥1）控制并发线程数（默认 1）；
- 失败时汇总打印并以退出码 1 结束。

## 9. 约定补充（第 51 轮）

- `pagella interop --matrix` 非 `--json` 输出单行摘要 `interop matrix: N sources, M cells, P pass, F fail`（全部 pass 退出 0，否则退出 3）；`--json` 输出 `pagella-oracle/diff@1`（`kind=interop-matrix`）。
- `pagella convert` 只接受已知输出扩展名：`pdf`、`docx`、`xlsx`、`pptx`、`epub`、`ofd`、`uof`、`wps`、`et`、`dps`（大小写不敏感）；未知输出扩展名（如 `.bin`）按用法错误退出 2 且不创建文件。
