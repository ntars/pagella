# K7 判据套件接入指南（Oracle Kit Adoption）

## 概述

`pagella-oracle` 可外供为通用判据套件。任何文档/数据内核只需提供
“源文件 → 产物指标”的适配器，即可得到统一的 report@1 判定报告。

## 接入步骤

1. **产出产物 JSON**：内核读取 case 文件，产出 `Artifact` JSON（`metrics` 为有序 name→value）。
2. **写适配器**：实现 `OracleAdapter` trait（`crates/oracle/src/lib.rs`）或编写脚本输出统一 JSON。
3. **运行套件**：`pagella oracle run --suite <name> --json` 或 `pagella oracle diff --kind <docx|xlsx|pptx> --golden <file> --actual <file> --json`。
4. **转换报告**：`python3 scripts/oracle_kit_report.py <result.json> -o <report.json>` → `pagella-oracle/report@1`。

## 字段表（report@1）

| 字段 | 类型 | 说明 |
|------|------|------|
| `schema` | string | 固定 `pagella-oracle/report@1` |
| `suite` | string | 套件名 |
| `case_id` | string | 用例标识 |
| `sha256` | string | 源文件 SHA-256 |
| `oracle` | object | `{app, version, build}` 判据机身份 |
| `metrics` | object | 有序指标名→数值（结构→几何→像素） |
| `verdict` | string | `pass` / `fail` |
| `tolerance` | number | 判定容差 |

## 示例命令

```sh
# 生成 toy kernel 结果
python3 examples/toy-kernel/toykv.py examples/toy-kernel/cases/case01.toykv -o /tmp/case01.json

# 转换为 report@1
python3 scripts/oracle_kit_report.py /tmp/case01.json -o /tmp/case01.report.json

# 验证一致性
bash scripts/verify_oracle_kit.sh
```

## 示例输出

参见 `docs/spec/examples/toy.report.json`。

## 一致性门禁

`scripts/verify_oracle_kit.sh` 核对：
- 协议字段在 toy 报告与模板中齐全且类型一致；
- 正确体全过，变异体必红；
- 缺字段/错误 schema 必须被拒绝。

## 自研来源与边界

- 协议字段与判定规则为 Pagella 自研；无第三方判据代码。
- 外部适配器只消费协议，不需要链接任何 Pagella 格式实现。
