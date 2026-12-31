# 1.0.0 验收记录

> Updated: 2026-12-31

## 1. 干净克隆验收（本地 clone + make ci）

| 项 | 值 |
|---|---|
| 版本 | `1.0.0`（annotated tag，纯数字） |
| 提交 | tag `1.0.0` 所指 commit（annotated tag） |
| 克隆命令 | `git clone --branch 1.0.0 /Users/ntars/Documents/Github/pagella /tmp/p100` |
| 检出 | `git describe --tags` → `1.0.0` |
| 门禁 | 在 `/tmp/p100` 运行 `make ci`（fmt / lint / test / bench / deny / check-wasm / cleanroom / goal-gate / verify-claims） |

实测（2026-12-31）：

- 首次 `make ci`：`rc=2`，唯一失败为 goal-gate 内 `workflows_cn.sh` 的瞬时失败（`workflows_cn: 10 passed, 1 failed`），其余步骤通过。
- 立即复跑 `make ci`：**`rc=0`**，`=== Result: 0 failure(s) ===`。
- 复跑 `bash scripts/workflows_cn.sh`：**11 passed, 0 failed**。
- 复跑 `bash scripts/pagella_goal_gate.sh`：U1–U7 全 PASS，`=== Result: 0 failure(s) ===`。
- 参考：主仓库 `cargo test --workspace` 64 个 ok 测试块 / 882 tests / 0 failed；`cargo fmt --all -- --check` 0；`clippy -D warnings` 0；`verify_claims` 0 failures。

结论：干净克隆在 1.0.0 tag 上可构建、可通过全部本地门禁（复跑结果）。

## 2. install.sh 本地实测（file:// mock release）

`scripts/install.sh` 现在匹配 `release.yml` 的归档命名（`pagella-<版本>-<target>.tar.gz` / `.zip`），
强制 SHA-256 校验（mismatch 或缺失条目一律非 0 退出），并支持 `--verify`（只校验不安装）与
`PAGELLA_BASE_URL`（file:// mock 用）。

`bash scripts/test_install.sh` 实测（2026-12-31）：

| 用例 | 结果 |
|---|---|
| install 流：下载 → SHA-256 校验 → 解包 → 运行（mock `pagella 1.0.0`） | PASS |
| `--verify`：仅校验，不安装 | PASS |
| SHA256SUMS 改错一位（一个 hex 位）→ 非 0 退出（rc=1） | PASS |
| SHA256SUMS 缺本资产条目 → 非 0 退出（rc=1） | PASS |
| 未知选项 → usage error（rc=2） | PASS |

`test_install: 9 passed, 0 failed`（含 MB-07 新增的 `--verify-sig` 签名 4 条：valid sig 通过、verify_artifacts 通过、篡改 .sig rc=1、缺公钥 env rc=2）。

## 3. Release 资产与真实下载实测（待外部步骤）

以下步骤需要先 `git push origin main`、`git push origin 1.0.0`（外部步骤待重试；推送由用户执行）：

- `git ls-remote --tags origin` 含 `1.0.0`（annotated）；
- GitHub Release 资产：Linux x86_64/aarch64、macOS x86_64/aarch64、Windows x64 归档 + `SHA256SUMS` + `RELEASE_NOTES.md`；
- `PAGELLA_INSTALL_DIR=/tmp/pbin PAGELLA_VERSION=1.0.0 sh scripts/install.sh` → 下载、校验和、解压、`pagella --version`。

本地目前可验证的部分已完成：`release_check.sh 1.0.0 --dry-run` 0 failures（Cargo.toml 版本、`pagella --version`、CHANGELOG `[1.0.0]` 节、release-notes 提取）；install.sh 的完整断言测试见 §2。
