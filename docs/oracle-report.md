# Oracle 报告格式

`pagella-oracle` 只消费“源文件 + 参考产物”，输出 `pagella-oracle/report@1` 报告；不读写被测格式，不访问网络。

JSON Schema：`schema/oracle-report-v1.json`。示例：
`corpus/oracle/examples/docx.json`、`xlsx.json`、`pptx.json`。

必填字段：

| 字段 | 含义 |
|---|---|
| `schema` | 固定为 `pagella-oracle/report@1` |
| `suite` | 套件名，例如 `smoke` |
| `case_id` | 用例标识，例如 `smoke-docx` |
| `sha256` | 源用例哈希；manifest 占位 `auto` 表示尚未入库 |
| `oracle` | `app` / `version` / `build`，标识真值机与固定版本 |
| `metrics` | 有序 metric 名到数值的映射；判据顺序为结构 → 几何 → 像素 |
| `verdict` | `pass` / `fail` / `skip` |
| `tolerance` | 判定容差，非负数字 |

命令：

```sh
pagella oracle list
pagella oracle run --suite smoke --json
pagella oracle verify --case smoke-docx --manifest corpus/oracle/manifest.json --json
```

`run --json` 输出数组；同一输入两次运行的字节一致。`verify` 对
`redistributable: false` 的用例返回 `skip`，只保留哈希与许可证记录，不入库源文件。
