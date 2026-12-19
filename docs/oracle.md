# Oracle 真值机口径

`pagella-oracle` 是独立的通用判据层：它只吃“源文件 + 参考产物”，吐
report@1 报告；不读写被测格式，不链接原厂代码或字体，不访问网络。

## 真值机

Office 三件套的真值机固定为同一版本、同一 build 的 Microsoft 365（Windows，
中文语言包）。版本、build、字体清单与 ARM/x64 一致性结论记入本文件后再作为
正式 oracle；在此之前 `corpus/oracle/manifest.json` 中的 `sha256: auto` 仅表示占位。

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

## Oracle 脚本

Windows 真值机上的三套脚本位于 `bench/oracle/`：

```powershell
powershell -File bench/oracle/word.ps1 -CaseDir corpus/office/docx-smoke
powershell -File bench/oracle/excel.ps1 -CaseDir corpus/office/xlsx-smoke
powershell -File bench/oracle/ppt.ps1 -CaseDir corpus/office/pptx-smoke
```

每套脚本接收 case 目录，输出单行 JSON（含 `case_id` 与有序 `metrics`），
由 `ScriptAdapter` 驱动并落入 report@1。macOS/Linux 上可用
`pagella oracle run --suite office --script <path>` 接任意输出同格式 JSON 的脚本。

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
