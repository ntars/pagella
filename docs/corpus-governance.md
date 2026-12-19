# 语料治理

## 原则

- 每个登记条目必须有：稳定 `id`、相对 `path`、SHA-256、字节数、格式、类别、语言、来源 id、来源 URL、许可证、可否再分发、用途。
- 文档字节不入库；`corpus/files/` 是本地缓存。
- 本地缓存与 `corpus/manifest.json` 用 `pagella-corpus verify` 逐项校验。
- `redistributable: false` 的条目只用于测试，不打包进发布物。
- 个人信息扫描：`scripts/corpus-pii-scan.sh [DIR]`，命中后先脱敏再登记。

## 审计命令

```sh
cargo run -p pagella-bench --bin pagella-corpus -- governance \
  --manifest corpus/manifest.json
```

输出 schema 为 `pagella.corpus-governance/v1`，包含：

- `total`、`redistributable`、`not_redistributable`、`by_license`；
- `missing`：各必需字段缺失计数；
- `incomplete`：缺字段条目 id 与字段名列表；
- `compliant`：是否全部条目满足治理要求。

## 当前快照（2026-12-19）

| 指标 | 值 |
|---|---|
| 总条目 | 1357 |
| 可再分发 | 0 |
| 不可再分发 | 1357 |
| 许可证 | Apache-2.0 1262 / MIT 87 / Public Domain (US) 8 |
| 治理完整 | true，缺失字段 0 |

当前语料均为本地测试参照，尚无可随发布物分发的条目；真实中文文档语料登记后需重新审计。

## Oracle 语料

Oracle 真值机使用独立清单 `corpus/oracle/manifest.json`（schema `pagella-oracle/corpus@1`），
由 `pagella oracle verify` 与 `scripts/verify_corpus.sh` 校验，不能与主流语料清单混用。
