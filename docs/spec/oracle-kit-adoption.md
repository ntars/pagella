# K7 判据套件接入指南（Oracle Kit Adoption）

## 概述

`pagella-oracle` 可外供为通用判据套件。任何文档/数据内核只需提供
“源文件 → 产物指标”的适配器，即可得到统一的 report@1 判定报告。

## 接入步骤

1. **产出产物 JSON**：内核读取 case 文件，产出 `Artifact` JSON（`metrics` 为有序 name→value）。
2. **写适配器**：实现 `OracleAdapter` trait（`crates/oracle/src/lib.rs`）或编写可执行脚本：接收一个用例路径参数，stdout 输出 `{"metrics":{name:number,...}}`。
3. **运行外部套件（CLI）**：`pagella oracle run --suite <name> --cases <dir> --adapter <script> --golden <dir> [--json]`；或内置套件 `pagella oracle run --suite <name> --json`；结构比对 `pagella oracle diff --kind <docx|xlsx|pptx> --golden <file> --actual <file> --json`。
4. **转换报告**：外部 CLI 已直接产出 `pagella-oracle/report@1`；单例结果也可用 `python3 scripts/oracle_kit_report.py <result.json> -o <report.json>` 转换。

## 外部脚本套件（`oracle run --cases --adapter --golden`）

- `--cases <dir>`：目录下每个非隐藏文件（按文件名去扩展名作 `case_id`）或子目录（目录名作 `case_id`）都是一个用例，按名称排序遍历；空目录报错（不空过）。
- `--adapter <script>`：可执行脚本（POSIX shebang 或二进制），以用例路径为唯一参数调用；stdout 必须是一个 JSON 对象，含非空数值对象 `metrics`（缺 `metrics`、空对象、非数字、非有限值或脚本非零退出 → 错误退出码 1）。
- `--golden <dir>`：每个用例读取 `<golden>/<case_id>.json`（格式 `{"metrics":{...}}`）；按 golden 中的指标计算 `|actual - golden|`，任一指标 > `1e-6` 该例 `verdict=fail`。
- 报告：`schema=pagella-oracle/report@1`、`suite=<name>`、`case_id`、`sha256`（用例文件内容；目录用例为排序后的相对路径+文件内容）、`oracle={app:"pagella-oracle",version:"1",build:"script:<path>"}`、`metrics`（delta）、`verdict`、`tolerance=1e-6`。
- 退出码：0 全部 pass；3 至少一例 fail（validation）；1 适配器输出/用例/金标/目录错误（runtime）；2 选项组合缺失（usage）。
- 示例（toy 内核 3 例）：

```sh
pagella oracle run --suite toy   --cases examples/toy-kernel/cases   --adapter examples/toy-kernel/toykv.py   --golden examples/toy-kernel/golden --json
```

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
# 直接经 CLI 跑 toy 内核全套 3 例（golden 在 examples/toy-kernel/golden/）
pagella oracle run --suite toy \
  --cases examples/toy-kernel/cases \
  --adapter examples/toy-kernel/toykv.py \
  --golden examples/toy-kernel/golden --json

# 单例：生成 toy kernel 结果并转换为 report@1
python3 examples/toy-kernel/toykv.py examples/toy-kernel/cases/case01.toykv -o /tmp/case01.json
python3 scripts/oracle_kit_report.py /tmp/case01.json -o /tmp/case01.report.json

# 验证一致性（含 CLI 外部套件与红探针）
bash scripts/verify_oracle_kit.sh
```

## 示例输出

参见 `docs/spec/examples/toy.report.json`。

## 一致性门禁

`scripts/verify_oracle_kit.sh` 核对：
- 协议字段在 toy 报告与模板中齐全且类型一致；
- 正确体全过，变异体必红；
- 缺字段/错误 schema 必须被拒绝；
- CLI 外部套件 `oracle run --cases --adapter --golden` 跑 toy 3 例全 pass；
- 红探针：golden 指标偏差 1.0 → `verdict=fail` 且退出码 3；适配器缺 `metrics` → 退出码 1。

## 自研来源与边界

- 协议字段与判定规则为 Pagella 自研；无第三方判据代码。
- 外部适配器只消费协议，不需要链接任何 Pagella 格式实现。
