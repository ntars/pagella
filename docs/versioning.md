# 版本与兼容承诺

> 适用版本：1.0.0（2026-12-31）

## 版本号规则

- 单一真源：`Cargo.toml` 的 `workspace.package.version`；README / CHANGELOG / tag / 产物必须一致（`scripts/verify_claims.sh` 断言）。
- 正式版：纯 `major.minor.patch`（无 `v` 前缀、无构建元数据）；git tag 使用同一纯数字字符串且为 annotated tag。
- 预发布：`-alpha.N` / `-beta.N` / `-rc.N`（N 从 1 起），不单列 CHANGELOG 小节，release notes 取 `[Unreleased]`。
- 语义化：不兼容改主号、新功能改次号、修 bug 改修号。
- 详细规则见 `docs/adr/0009-versioning.md` 与 `docs/release.md`。

## 稳定接口与兼容承诺

| 契约 | 当前版本 | 不兼容变更条件 | 弃用流程 |
| --- | --- | --- | --- |
| `doc-ir`（`IR_SCHEMA_VERSION`） | **v1** | 升 `IR_SCHEMA_VERSION = 2` 并走 RFC | 旧字段标记 `deprecated` ≥ 1 个 minor；迁移说明放 `docs/ir.md` |
| `pagella-oracle/report@1` / `diff@1` | **v1** | 改 schema 名（`@2`）并走 RFC | 旧 schema 至少保留 1 个 minor，`docs/oracle-report.md` 记迁移 |
| CLI（命令名、退出码 0/1/2/3、`--json` schema） | `pagella.<cmd>/v1` | major 版本；或新命令名 | 旧命令/字段标记 `deprecated` ≥ 1 个 minor（`docs/api.md`） |
| HTTP/MCP（`serve`） | `pagella.serve/v1` | major 版本 | 端点保留 ≥ 1 个 minor，`docs/spec/http-api.md` 记变更 |
| 库 crate API（`pagella-*`） | 1.x | 需 major（1.x 内只增不破坏） | 编译期 `#[deprecated]` 注明替代项 |

- 兼容承诺只覆盖上述公开契约；内部模块（`pub(crate)` / 私有函数 / 测试辅助）可随时改。
- 发现契约变更时，先在 `docs/compatibility.md` 的变更记录里加一行。

## 弃用流程

1. 在代码/文档中标注 deprecated 并写明替代项。
2. 至少保留 1 个 minor 周期（LTS 期间至少 6 个月）。
3. 下一个 major 版本移除；移除记录进 `docs/compatibility.md`。

## 与构建产物的关系

- 单一可执行文件 `pagella` 与库 crate 同版本号（`workspace.package.version`）。
- WASM 包 `pagella-wasm`、WASM npm 包（后续）沿用同版本号。
