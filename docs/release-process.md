# 发布流程（Release Process）

> 适用版本：1.0.0（2026-12-31）；与 `docs/release.md` 配套（后者是规则与命令速查）。

## 分支与提交

- `main` 受保护；功能在分支上开发后开 PR。
- 提交规范：Conventional Commits（`<type>(<scope>): <subject>`）。
- 发布从 `main` 上的某个 commit 打 tag，不在分支上写版本号后再合并之外的历史。

## 发布步骤

1. 本地门禁：`make ci`（fmt/lint/test/bench/deny/check-wasm/cleanroom/goal-gate/verify-claims）全绿；`scripts/test_install.sh` 通过。
2. 版本号与文档：`Cargo.toml` → `CHANGELOG.md`（`[Unreleased]` 收成 `## [x.y.z]` 或预发布保持 `[Unreleased]`）→ README/`docs/api.md`/`docs/index.md` 同步 → `bash scripts/verify_claims.sh` 0 failures。
3. 本地校验：`bash scripts/release_check.sh <version> --dry-run` 0 failures（`release-notes.sh` 提取非空）。
4. 打 annotated tag：`git tag -a <version> -m "<version>"`；push：`git push origin main` 和 `git push origin <version>`。
5. `release.yml` 矩阵构建（linux x86_64/aarch64、macOS x86_64/aarch64、Windows x64）并上传资产 + `SHA256SUMS` + `RELEASE_NOTES.md`。
6. 验收：`bash scripts/release_check.sh <version>`（含 tag 检查）0 failures；`docs/acceptance.md` 记录资产 SHA 与 run id。
7. 干净克隆验收：`git clone --branch <version> <repo> /tmp/p100 && cd /tmp/p100 && make ci`。

## 回滚与热修

- 已发布 tag 不可重写/强推；出问题就发新的 patch 版本。
- 热修从 `main` 切 `hotfix/<version>` → 修复 + 回归测试 → `make ci` → 合回 `main` → 按上述步骤发 patch。
- 泄露凭据：立即轮换，`git filter-repo` 清理历史并公告；仅删除提交不够（见 `SECURITY.md`）。
- 发布失败（CI 红 / 资产缺失）：删 Release（保留 tag）并在 `docs/acceptance.md` 记原因，修复后重新发版。
