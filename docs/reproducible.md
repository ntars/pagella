# 可复现构建（Reproducible Builds）

> 适用版本：1.0.0（2026-12-31）

## 方法

`bash scripts/reproducible.sh`：

1. 以 `RUSTFLAGS="--remap-path-prefix=$ROOT=/build/pagella"` 固定源码路径；
2. 在两个独立的 target 目录（`${TMPDIR:-/tmp}/pagella-repro/a`、`/b`）各执行一次
   `cargo build --release --locked -p pagella-cli`；
3. 比较两个产物的 SHA-256（相同则 PASS；不同则 `cmp -l` 打印差异前几行并失败）。

## 实测（2026-12-31，macOS arm64）

| 构建 | SHA-256 | 大小（字节） |
| --- | --- | --- |
| A | `d7becb21567122ef465ad3e6f07364f28fc1eff81752a28e614a8635b27aadbd` | 5,256,528 |
| B | `d7becb21567122ef465ad3e6f07364f28fc1eff81752a28e614a8635b27aadbd` | 5,256,528 |

结果：**同 hash** — `PASS: reproducible build (identical SHA-256)`。

## 前提与边界

- `[profile.release]`：`lto = "thin"`、`codegen-units = 1`、`strip = true`。
- `Cargo.lock` 入库且 `--locked`（依赖版本固定）。
- 本次实测为**同机两次构建**；跨平台/跨工具链（macOS ↔ Linux ↔ Windows，不同 rustc/ld 版本）未验证，可能出现字节差异。发布产物仍以 `SHA256SUMS` 为校验基准。
- 若出现差异：脚本 `cmp -l` 显示首个差异偏移；排查工具链/链接器差异后在本文件登记（同 hash 或差异说明）。

## 复跑命令

```sh
bash scripts/reproducible.sh
# 可选：PAGELLA_REPRO_ROOT=/some/dir bash scripts/reproducible.sh
```
