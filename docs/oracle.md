# Oracle 真值机口径

`pagella-oracle` 是独立的通用判据层：它只吃“源文件 + 参考产物”，吐
report@1 报告；不读写被测格式，不链接原厂代码或字体，不访问网络。

## 真值机

真值机固定为**自研语料 + 自研真值表**：

- 自研语料：`corpus/selfhosted/manifest.json`（6660 份，MIT，SHA-256 登记）；
- 自研真值：`corpus/oracle/<sha256>.json`（与源文件哈希绑定）；
- 批次：`first` 20 份/格式、`second` 200 份/格式、`third` 2000 份/格式。

`corpus/oracle/manifest.json` 中的 `sha256: auto` 仅表示占位（未登记或外部语料）。

判据顺序不可颠倒：

1. 结构：页数 / 行数 / 单元格值；
2. 几何：bbox / 列宽 / 折行位置；
3. 像素：栅格化后的 SSIM。

任何一层 fail 即整例 fail，不用后一层掩盖前一层。

## 语料许可

manifest 每个 case 必须写 `license` 与 `redistributable`。NC 或不可再分发语料
只保存哈希与许可字段，`oracle verify` 返回 `skip`，不入库源文件。

校验脚本：

```sh
scripts/verify_corpus.sh
```

## Oracle 脚本与灵敏度门禁

- `pagella-oracle::ScriptAdapter` 接任意输出统一 JSON（含有序 `metrics`）的脚本；
  `pagella oracle run --suite <name> --cases <dir> --adapter <script> --golden <dir> [--json]`
  可对任意外部内核跑整套用例与 golden 比对（toy 示例见 `examples/toy-kernel/`）；
  旧的 `pagella oracle run --suite office --script <path>` 保留兼容。
- 灵敏度门禁：`scripts/oracle_sensitivity.py`（U7），对 docx/xlsx/pptx 各字段做单点变异，
  要求每个变异都被 `oracle diff` 检出；`scripts/pagella_goal_gate.sh` 已接入。
- 自研基准：`scripts/verify_selfhosted_corpus.py` 对 20/20 份自研 docx 做真值回归。

## 外部消费者接入

新格式只需实现 `OracleAdapter`，不碰判据引擎：

```rust
use pagella_oracle::{Artifact, Metrics, OracleAdapter, OracleError};
use std::path::Path;

struct MyAdapter;
impl OracleAdapter for MyAdapter {
    fn id(&self) -> &str { "my-format" }
    fn prepare(&self, case: &Path) -> Result<(), OracleError> { Ok(()) }
    fn run(&self, _case: &Path) -> Result<Artifact, OracleError> {
        Ok(Artifact { metrics: Metrics::default() })
    }
    fn diff(&self, _golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError> {
        Ok(actual.metrics.clone())
    }
}
```

报告格式与判读见 [oracle-report.md](oracle-report.md)。


## 套件列表（U3/U4）

`pagella oracle list` 现输出：`smoke`、`office`、`cn`、`reverse`、`realistic`。

- `cn`：K-07/K-01…K-05/编码/clreq 自研语料计数度量（7 用例：caj/invoice/license/ocr/x06/encoding/clreq），
  数据来自 `corpus/oracle/cn-*.json` 与 `corpus/cn/suite/<case>/actual.json`（`scripts/gen_oracle_cn_artifacts.py` 生成）。
- `reverse`：逆向自研语料度量（4 用例：caj/x06/encoding/ofd-roundtrip），
  数据来自 `corpus/oracle/reverse-*.json` 与 `corpus/reverse/suite/<case>/actual.json`。
- 两者已接入 `scripts/pagella_goal_gate.sh` 的 U3/U4。
