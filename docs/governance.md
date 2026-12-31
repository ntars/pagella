# 治理（Governance）

> 适用版本：1.0.0（2026-12-31）

本项目是 MIT 许可的单仓库 Rust 工作区（27 crates）。治理以「可复核的证据」为准：
所有决定都留痕在仓库里（ADR / RFC / CHANGELOG / 待做清单）。

## 角色

| 角色 | 职责 | 权限 |
| --- | --- | --- |
| Maintainer（维护者） | 合并 PR、打 tag/发 Release、裁决 RFC、处理安全报告、维护路线图 | 合并、打 tag、发布 |
| Reviewer（审阅者） | 由 maintainer 按领域指派，审阅 PR 的正确性、测试与文档 | 审阅、批准 |
| Contributor（贡献者） | 提交 Issue / PR / RFC 草案 | 开 Issue、提 PR |

- 维护者名单见 `CODEOWNERS`；职责轮换由 maintainer 在 release 记录中更新。
- 任何合并都需要至少 1 名 reviewer 批准 + 本地 `make ci` 全绿（见 `CONTRIBUTING.md`）。

## 决策

| 决定类型 | 落盘形式 | 流程 |
| --- | --- | --- |
| 日常改动（修 bug、补测试、文档） | PR + Conventional Commit | PR 审阅 + `make ci` 绿 → 合并 |
| 不可逆决定（依赖、许可、存储格式、边界） | `docs/adr/NNNN-*.md`（ADR，Accepted/Rejected） | 写 ADR → PR 讨论 → maintainer 裁决 |
| 跨领域或接口级变更（IR、`report@1`、HTTP API、CLI 约定） | `docs/rfc/NNNN-*.md`（RFC） | 见下「RFC 流程」 |
| 版本/发布 | `CHANGELOG.md` + tag + GitHub Release | 见 `docs/release-process.md` |

## RFC 流程

1. 复制 `docs/rfc/0000-template.md` 为 `docs/rfc/NNNN-<slug>.md`，填「问题 / 方案 / 兼容性 / 取舍 / 回滚 / 验收」。
2. 提 PR，公开评论 ≥ 5 个工作日（无异议可提前结束）。
3. Maintainer 裁决，把头部 `状态:` 改为 `accepted` / `rejected` / `withdrawn` 并写日期。
4. accepted 的 RFC 进入路线图；实现 PR 在提交信息里引用 RFC 编号。
5. 已接受 RFC 的实质修改需要新 RFC 或在原 RFC 写「修订」小节。

## 安全

- 漏洞通过 GitHub Security Advisories 私下报告（见 `SECURITY.md`），公开前不披露细节。
- 响应时限见 `SECURITY.md`；修复随下一个 patch/minor 发布，必要时发安全公告。
- 禁止在仓库中提交密钥、口令、私有语料（`scripts/corpus-pii-scan.sh` 与 `cleanroom_check.sh` 把关）。

## 变更

- 本文件由 maintainer 维护；治理规则变更需通过 RFC 或 ADR 记录。
