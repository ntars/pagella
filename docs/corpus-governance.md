# 语料治理

## 原则

- **唯一验收标准**：自研语料 `corpus/selfhosted/manifest.json`（`pagella.corpus/v1`）+ 自研真值 `corpus/oracle/<sha256>.json` + 自研字体 `assets/fonts/PagellaSelfhosted.ttf`。
- 每个登记条目必须有：稳定 `id`、相对 `path`、SHA-256、字节数、格式、类别、语言、来源 id、来源 URL、许可证、可否再分发、用途。
- 第三方本地缓存 `corpus/files/` 与 `corpus/manifest.json` 仅作开发冒烟，不入库、不作判据、不打包进发布物。
- 个人信息扫描：`scripts/corpus-pii-scan.sh [DIR]`，命中后先脱敏再登记。

## 审计命令

```sh
cargo run -p pagella-bench --bin pagella-corpus -- governance \
  --manifest corpus/selfhosted/manifest.json
```

输出 schema 为 `pagella.corpus-governance/v1`，包含 `total`、`redistributable`、`not_redistributable`、`by_license`、`missing`、`incomplete`、`compliant`。

## 当前快照（2026-12-26，自研语料）

| 指标 | 值 |
|---|---|
| 总条目 | 6660 |
| 可再分发 | 6660 |
| 不可再分发 | 0 |
| 许可证 | MIT 6660 |
| 治理完整 | true，缺失字段 0 |
| 真值绑定 | `corpus/oracle/<sha256>.json` × 6660 |

自研语料由 `scripts/gen_selfhosted_corpus.py` 确定性生成（first/second/third 批次各 20/200/2000 份每格式）：DOCX 2220 / XLSX 2220 / PPTX 2220；人名、单位与电话均为虚构，PII 扫描 0 命中。

## Oracle 语料

Oracle 真值机使用独立清单 `corpus/oracle/manifest.json`（schema `pagella-oracle/corpus@1`），由 `pagella oracle verify` 与 `scripts/verify_corpus.sh` 校验；自研真值表按源文件 SHA-256 命名并绑定，见 `docs/oracle.md`。
