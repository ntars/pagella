# 兼容性矩阵与变更记录

> 适用版本：1.0.0（2026-12-31）

## 当前兼容矩阵

| 接口 / 格式 | 当前版本 | 兼容承诺 | 备注 |
| --- | --- | --- | --- |
| `doc-ir` 结构 | v1（`IR_SCHEMA_VERSION = 1`） | 1.x 内不变；变更走 RFC | `crates/pagella-ir`、`docs/ir.md` |
| `pagella-oracle/report@1` | v1 | 只加字段，不改语义 | `docs/oracle-report.md` |
| `pagella-oracle/diff@1` | v1 | 同上 | `docs/diff` 相关 |
| CLI 命令与退出码 | `pagella.<cmd>/v1`（0/1/2/3） | 1.x 内只增不改 | `docs/api.md` |
| HTTP / MCP（`serve`） | `pagella.serve/v1` | 1.x 内只增不改 | `docs/spec/http-api.md`（待写） |
| 格式读写 | DOCX/XLSX/PPTX/EPUB/OFD/PDF/XLS/DOC/PPT/WPS/CAJ | 读取向后兼容；写入为当前规格 | `docs/spec/formats.md` |
| 字体与语料 | `PagellaSelfhosted.ttf`、`corpus/selfhosted` | 内容哈希冻结 | `docs/provenance.md` |

## 变更记录

| 日期 | 版本 | 变更 | 兼容性影响 |
| --- | --- | --- | --- |
| 2026-12-31 | 1.0.0 | 首个正式版；`doc-ir` v1 / `report@1` / CLI v1 冻结 | 无（首次发布） |
| 2026-12-31 | 1.0.0 | 版本号 `1.0.0-alpha.6` → `1.0.0-rc.1` → `1.0.0` | 无 API 变更 |

## 弃用与移除

- 目前无已弃用（deprecated）项、无移除项。
- 新增弃用或移除时，按 `docs/versioning.md` 的弃用流程更新本表与对应接口文档。
