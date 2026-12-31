# 1.0.0 验收记录

> Updated: 2026-12-31（第 45 轮实测：tag、Release 8 资产、真实 install.sh、篡改校验、干净克隆 `make ci`）

## 1. 发布概览

| 项 | 值 |
|---|---|
| 版本 | `1.0.0`（annotated tag，纯数字，无 `v` 前缀） |
| tag | `1.0.0` → commit `7cb963c7`（annotated tag object `f65eebad`；`git ls-remote --tags origin` 含 `refs/tags/1.0.0` 与 peeled `refs/tags/1.0.0^{}` → `7cb963c71772fe894c194b601d61681c3156c6d1`） |
| Release URL | https://github.com/ntars/pagella/releases/tag/1.0.0 |
| Release 发布 | 2026-12-31T13:58:39Z（非 draft / 非 prerelease） |
| Release workflow run | https://github.com/ntars/pagella/actions/runs/52976342511（notes + 5 平台 build + release，全部 success） |
| Release 正文 | `scripts/release-notes.sh 1.0.0` 从 `CHANGELOG.md` 提取的 `## [1.0.0] - 2026-12-31` 一节原文（与 Release body 逐行 diff 仅差 GitHub 追加的 1 个尾随空行） |
| 资产数 | **8**：5 平台单文件归档 + `SHA256SUMS` + `RELEASE_NOTES.md` + `sbom.cdx.json` |
| CI（tag 提交 `7cb963c7`） | https://github.com/ntars/pagella/actions/runs/52976333552：17 jobs 中仅 `test (windows-latest)` 失败（2 个 POSIX shell-script 测试，见 §5）；后续 `250afe21` / `1aa0851c` 修复 Windows 兼容性 |
| CI（代码修复提交 `1aa0851c`） | https://github.com/ntars/pagella/actions/runs/52979055902（17/17 success；见 §5） |

> 发布前修正说明：首次推送 tag `1.0.0` 指向 `80f8b5be` 时，`release.yml` 因 step `if` 引用 `secrets` 被 GitHub Actions 拒绝（0s 失败、无 job、无 Release，run `52976007757` / `52976011288`）。修复 `.github/workflows/release.yml`（`dist/RELEASE_NOTES.md` 随资产上传 + 用 step output 判断签名密钥）与跨平台测试后，在尚未发布任何 Release 前把本地 annotated tag 重指到 `7cb963c7` 并重推，触发 Release run `52976342511` 全绿并创建 `1.0.0` Release。
>
> 签名：仓库未配置 `PAGELLA_SIGNING_KEY` secret，故本 Release 不含 `SHA256SUMS.sig`；`install.sh --verify-sig` 的本地 mock 签名测试通过（`scripts/test_install.sh` 9/9）。

## 2. Release 资产与 SHA256（2026-12-31 实测）

下载前缀：`https://github.com/ntars/pagella/releases/download/1.0.0/`

| 资产 | 大小 (bytes) | SHA256 |
|---|---|---|
| `pagella-1.0.0-aarch64-apple-darwin.tar.gz` | 2,708,902 | `3047c7b629a34e352f89101a98e5df8990cfe0fd5aa2f5de26ecfe1de1029550` |
| `pagella-1.0.0-aarch64-unknown-linux-gnu.tar.gz` | 2,764,551 | `61c25c39789c8daee88d97d89cd7b6c90ff9cfcc1f9aa3fa7f6b096a71da7bda` |
| `pagella-1.0.0-x86_64-apple-darwin.tar.gz` | 2,957,774 | `ce81c3ca336bb6b7b144e190bed6681b4c0f1786af448a3c1b2e68d96e7158fb` |
| `pagella-1.0.0-x86_64-pc-windows-msvc.zip` | 2,954,682 | `567105ebf88298a9e828302cfd31c3c0fe25581fd4ca96221491580cff0ad971` |
| `pagella-1.0.0-x86_64-unknown-linux-gnu.tar.gz` | 3,012,606 | `71d2608aa207cec46d0f42471503801c44a61b87e6fe57a1207db6ffa0bbfc1a` |
| `RELEASE_NOTES.md` | 23,586 | `c4799b4b4a703504a86418d20cbd94cac2f54797718651bca197535ba229aa8b` |
| `sbom.cdx.json` | 98,883 | `9f1d6c191a060611a81593651289f18b01b447d5e8ee3c46379fc51672aefba3` |
| `SHA256SUMS` | 547 | `541ca0b4588ba809eb6b58d5664f0a68934c19707ff278247636eeff3bc81bf2` |

核验：

- `gh release view 1.0.0 -R ntars/pagella --json assets` 的 8 个资产 digest 与上表一致；
- 下载的 `SHA256SUMS` 自身 sha256 = `541ca0b4588ba809eb6b58d5664f0a68934c19707ff278247636eeff3bc81bf2`，其中 5 个归档哈希与 GitHub Release API digest 一致；
- Windows 归档在 `SHA256SUMS` 中为 `<hash> *pagella-...zip`（Windows `sha256sum` 二进制标记），其余 4 个归档为 `<hash>  pagella-....tar.gz`。

## 3. install.sh 端到端实测（真实 GitHub Release）

命令（2026-12-31 21:58 CST）：

```sh
PAGELLA_INSTALL_DIR=/tmp/pbin PAGELLA_VERSION=1.0.0 sh scripts/install.sh
```

实测输出：

```text
# stdout
installed pagella to /tmp/pbin/pagella
# stderr
downloading https://github.com/ntars/pagella/releases/download/1.0.0/pagella-1.0.0-aarch64-apple-darwin.tar.gz
verified pagella-1.0.0-aarch64-apple-darwin.tar.gz (sha256 3047c7b629a34e352f89101a98e5df8990cfe0fd5aa2f5de26ecfe1de1029550)
```

```sh
$ /tmp/pbin/pagella --version
pagella 1.0.0
```

- rc=0；安装后的 `/tmp/pbin/pagella` 大小 5,324,016 bytes，sha256 `b313dc4189b0393bd0718bc217bb4e93db700c5095c8704bfd15281820f503e7`。

篡改校验用例（真实资产 + 本地 mock 目录，未改仓库脚本）：

1. 下载真实资产 `pagella-1.0.0-aarch64-apple-darwin.tar.gz`（实测 sha256 `3047c7b6…`，与 Release/`SHA256SUMS` 一致）。
2. 在临时目录的 `SHA256SUMS` 中把该资产哈希首位 `3` 改为 `1`（`1047c7b6…`）。
3. 运行 `PAGELLA_BASE_URL=file://<tmp> PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR=/tmp/pbin-tamper sh scripts/install.sh`：

```text
rc=1
stderr:
downloading file:///tmp/pagella-tamper.jZ97hb/pagella-1.0.0-aarch64-apple-darwin.tar.gz
checksum mismatch for pagella-1.0.0-aarch64-apple-darwin.tar.gz: expected 1047c7b629a34e352f89101a98e5df8990cfe0fd5aa2f5de26ecfe1de1029550, got 3047c7b629a34e352f89101a98e5df8990cfe0fd5aa2f5de26ecfe1de1029550
```

- 未生成 `/tmp/pbin-tamper/pagella`；临时篡改目录随后删除（未留篡改）。

其它断言（2026-12-31 复跑）：

- `bash scripts/test_install.sh` → `test_install: 9 passed, 0 failed`（安装流 / `--verify` / 改一位 rc=1 / 缺条目 rc=1 / 未知选项 rc=2 / `--verify-sig` 4 条）。
- `bash scripts/release_check.sh 1.0.0` → `=== release_check: 0 failure(s) ===`（版本、`pagella --version`、CHANGELOG 节、release notes、annotated tag、tag 可达 origin/main）。

## 4. 干净克隆验收（tag 1.0.0 + make ci）

| 项 | 值 |
|---|---|
| tag / 提交 | `1.0.0` / `7cb963c71772fe894c194b601d61681c3156c6d1` |
| 克隆命令 | `rm -rf /tmp/p100 && git clone --branch 1.0.0 /Users/ntars/Documents/Github/pagella /tmp/p100` |
| 检出 | `git describe --tags` → `1.0.0`；`git status --short` 空 |
| 门禁 | `cd /tmp/p100 && make ci` |

实测（2026-12-31 21:51–21:54 CST）：

- `make ci` **rc=0**；66 个 `test result: ok` 块（含 27 个 Doc-tests 空块）累计 **889 passed / 0 failed**；
- 组成命令全部通过：`cargo fmt --all -- --check`（rc=0）、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`bench --suite smoke --json`、`cargo deny check`、`cargo check --workspace --target wasm32-unknown-unknown`、`cleanroom_check.sh`（`Summary: 0 violation(s)`）、`pagella_goal_gate.sh`（U1–U7 全 PASS，`=== Result: 0 failure(s) ===`）、`verify_claims.sh`（`=== verify_claims: 0 failure(s) ===`）。

说明：干净克隆验证的是 tag `1.0.0` 指向的 `7cb963c7`；其后的 `250afe21` / `1aa0851c` 仅测试跨平台兼容修复（POSIX shell 测试限 Unix、golden 快照 CRLF 归一化），产品代码未变。

## 5. CI / Release / Nightly 失败与修复记录

| run | 提交 | 结果 | 说明 |
|---|---|---|---|
| Release [52976342511](https://github.com/ntars/pagella/actions/runs/52976342511) | tag `1.0.0` → `7cb963c7` | ✅ success（7 jobs） | notes + 5 平台 build + release 全部 success；创建 Release `1.0.0` 与 8 资产 |
| CI [52976333552](https://github.com/ntars/pagella/actions/runs/52976333552) | `7cb963c7` | ❌ failure（15 success / 1 failure / 1 skipped） | 唯一失败 `test (windows-latest)`：`corpus_verification_script_checks_manifest`（`crates\pagella-cli\tests\cli.rs:2047`，`stderr:` 空）与 `oracle_office_suite_can_use_external_script`（`cli.rs:2092`，`left: Some(1) right: Some(0)`）；两者均依赖 POSIX bash/可执行 shell 脚本 |
| CI [52977350137](https://github.com/ntars/pagella/actions/runs/52977350137) | `250afe21` | ❌ failure（16 success / 1 failure） | `test (windows-latest)`：`pagella-ir` `golden_snapshots_match_or_update` 因 Windows 检出 CRLF 失败：`left: "IR-SNAPSHOT 0\n..."` / `right: "IR-SNAPSHOT 0\r\n..."` |
| CI [52979055902](https://github.com/ntars/pagella/actions/runs/52979055902) | `1aa0851c` | ✅ success（17/17） | 修复后全绿（fmt/clippy/test×3/build×5/wasm/platforms/selfhosted/claims/deny/coverage/bench） |
| Nightly fuzz [52943644359](https://github.com/ntars/pagella/actions/runs/52943644359) | `cde8bf8`（推送前远端 main） | ❌ failure（8 jobs） | 所有 job 报 `error: the option Z is only accepted on the nightly compiler`（`rust-toolchain.toml` 固定 stable 覆盖 nightly）；已在 `7cb963c7` 给 fuzz run step 加 `RUSTUP_TOOLCHAIN: nightly`，本地 `RUSTUP_TOOLCHAIN=nightly cargo fuzz build pdf_lexer` rc=0（cargo-fuzz 0.13.2 / rustc 1.103.0-nightly / 10 targets） |

修复提交：

- `7cb963c7` `ci: fix release workflow parse error, include RELEASE_NOTES asset, cross-platform tests`：`.github/workflows/release.yml`（`secrets` 不进 `if`、`dist/RELEASE_NOTES.md` 资产、签名 step 改 output 判断）、`nightly-fuzz.yml`（`RUSTUP_TOOLCHAIN: nightly`）、`canvas.rs`（按目标架构断言 `neon`/`avx2`/`scalar`）、`serve.rs` 测试（路径 JSON 转义，修 Windows 路径）。
- `250afe21` `test: gate POSIX shell-script integration tests to Unix`：`cli.rs` 两个 shell 脚本测试加 `#[cfg(unix)]`。
- `1aa0851c` `test: normalize CRLF when comparing IR golden snapshots on Windows`：`golden.rs` 读取期望快照后 `.replace("\r\n", "\n")`。

独立 `docs` workflow（GitHub Pages）失败（与本次发布无关，自 2026-12-28 起存在）：`actions/configure-pages@v5` 报
`Get Pages site failed. Please verify that the repository has Pages enabled and configured to build using GitHub Actions... Error: Not Found - https://docs.github.com/rest/pages/pages#get-a-pages-site`。仓库未启用 Pages，未改动该外部设置。

## 6. 已知边界

- K-06 容器/实机：本机 `command -v docker podman qemu-system-x86_64` 无输出（rc=1，本机无容器运行时），麒麟 V10 / 统信 UOS 实机未验证；loongarch64 两个 target `cargo check` PASS，但链接缺 glibc/musl sysroot（`rust-lld: error: unable to find library -lc`），无可运行二进制（需实机）。musl 静态二进制已重产并 `file` 校验 static-pie；详见 `docs/platforms.md`。
- Release 签名：未配置 `PAGELLA_SIGNING_KEY`，无 `SHA256SUMS.sig` 资产；`--verify-sig` 路径由 `scripts/test_install.sh` 的 mock 签名测试覆盖。
- Windows 归档在 `SHA256SUMS` 中带 `*` 二进制标记；本次 `install.sh` 端到端实测在 macOS arm64 完成，Windows 未做 `sh scripts/install.sh` 实测（Windows 分发以 zip / scoop 为主）。
