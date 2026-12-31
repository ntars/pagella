# Oracle 判据套件外供协议（report@1 / diff@1）

`pagella-oracle` 可外供为通用判据套件：任何文档内核只需提供“源文件 → 产物指标”的
适配器，即可得到统一的 report@1 判定报告，无需接入 Pagella 的其他部分。

## report@1（`pagella-oracle/report@1`）

字段（由 `Report::to_json` 输出）：

| 字段 | 类型 | 说明 |
|------|------|------|
| `schema` | string | 固定 `pagella-oracle/report@1` |
| `suite` | string | 套件名（`smoke` / `office` / `cn` / `reverse` ...） |
| `case_id` | string | 用例标识 |
| `sha256` | string | 源文件 SHA-256 |
| `oracle` | object | `{app, version, build}` 判据机身份 |
| `metrics` | object | 有序指标名→数值（`BTreeMap` 序列化） |
| `verdict` | string | `pass` / `fail` |
| `tolerance` | number | 判定容差 |

## diff@1（`pagella-oracle/diff@1`）

`oracle diff --kind docx|xlsx|pptx --golden <file> --actual <file> [--json]`：

- docx：`page_count_delta`、`line_count_delta`、`line_y_max_delta`、`line_text_mismatch_ratio`；
- xlsx：`cell_count_delta`、`cell_value_mismatch_ratio`、`formula_mismatch_ratio`、
  `number_format_mismatch_ratio`、`page_break_mismatch_ratio`、`column_width_max_delta`；
- pptx：`page_count_delta`、`shape_count_delta`、`bbox_max_delta`、`wrap_line_count_delta`。

判定规则：任何指标非零即整例 fail（结构 → 几何 → 像素顺序）。

## 接入一个非文档内核（Toy 示例）

只需实现 `OracleAdapter`（见 `crates/oracle/examples/toy_adapter.rs`）：

```rust
use pagella_oracle::{Artifact, Metrics, OracleAdapter, OracleError};
use std::path::Path;

struct ToyAdapter;
impl OracleAdapter for ToyAdapter {
    fn id(&self) -> &str { "toy" }
    fn prepare(&self, _case: &Path) -> Result<(), OracleError> { Ok(()) }
    fn run(&self, _case: &Path) -> Result<Artifact, OracleError> {
        Ok(Artifact { metrics: Metrics::from_pairs(&[("size_delta", 0.0)]) })
    }
    fn diff(&self, _golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError> {
        Ok(actual.metrics.clone())
    }
}
```

## 外部脚本套件 CLI（`oracle run --cases --adapter --golden`）

不写 Rust 也可接入：

```sh
pagella oracle run --suite <name> --cases <dir> --adapter <script> --golden <dir> [--json]
```

- 遍历 `--cases` 下的文件/子目录（按名排序；空目录报错），以用例路径调用 `--adapter` 脚本；
- 脚本 stdout 返回 `{"metrics":{name:number,...}}`（缺失/空/非数字 → 运行时错误退出 1）；
- 与 `--golden/<case_id>.json` 的 `metrics` 做绝对差，任一 > `1e-6` 判 fail，CLI 退出码 3；
- 报告字段 `oracle.build = script:<path>`，`sha256` 为用例内容哈希（目录按排序后的相对路径+内容）；
- 无/缺选项（usage）退出 2；全部 pass 退出 0。toy 示例：`examples/toy-kernel/{cases,golden}` + `toykv.py`。

## 灵敏度门禁

`scripts/oracle_sensitivity.py` 对 docx/xlsx/pptx 各字段做单点变异，要求全部被检出
（10 mutations, 0 failures），已接入 `scripts/pagella_goal_gate.sh`（U7）。

## 自研来源与边界

- 协议字段与判定规则为 Pagella 自研；无第三方判据代码。
- 外部适配器只消费协议，不需要链接任何 Pagella 格式实现。
