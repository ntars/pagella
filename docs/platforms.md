# 信创与平台矩阵（K-06）

验证日期：2026-12-28（`bash scripts/check_platforms.sh` / `make platforms` 自动复跑）。所有命令在仓库根执行；`uname -m` 为构建机架构。

| 平台 / 目标 | 状态 | 命令 | 记录 |
|-------------|------|------|------|
| macOS arm64（本机） | ✅ 已验证 | `uname -m` → `arm64`；`cargo test --workspace` | `sw_vers` → macOS 27.3（Build 26C62）；2026-12-28 复跑 529 tests |
| Linux x86_64（glibc） | ✅ 交叉编译 | `cargo check --workspace --target x86_64-unknown-linux-gnu` | exit 0，2026-12-28 复跑 `scripts/check_platforms.sh` PASS |
| Linux aarch64（glibc，鲲鹏/飞腾通用 ABI） | ✅ 交叉编译 | `cargo check --workspace --target aarch64-unknown-linux-gnu` | exit 0，2026-12-28 复跑 PASS |
| Windows x86_64（MSVC） | ✅ 交叉编译 | `cargo check --workspace --target x86_64-pc-windows-msvc` | exit 0，2026-12-28 复跑 PASS |
| WASM32 | ✅ 编译 | `cargo check --workspace --target wasm32-unknown-unknown`（`make check-wasm`） | exit 0，2026-12-28 复跑 PASS；`getrandom` 启用 `js` feature |
| Linux x86_64（musl 静态） | ⚠️ 脚本就绪，target 未安装 | `bash scripts/build_static.sh x86_64-unknown-linux-musl` | 需先 `rustup target add x86_64-unknown-linux-musl`（本机未安装，脚本报明确错误） |
| 麒麟 V10 / 统信 UOS | ⚠️ 需 Linux 容器或镜像 | 在镜像中 `cargo test --workspace` / `ldd target/debug/pagella` | 尚未在本机验证，见下「阻塞」 |
| LoongArch64 / 海光 | ⚠️ 需 cross 工具链 | `cargo check --target loongarch64-unknown-linux-gnu` | 本机 rustup 无该 target，阻塞 |

## 静态单二进制

```sh
rustup target add x86_64-unknown-linux-musl
bash scripts/build_static.sh x86_64-unknown-linux-musl
ldd target/x86_64-unknown-linux-musl/release/pagella
./target/x86_64-unknown-linux-musl/release/pagella --version
```

脚本在 `ldd` 输出含 `libc.so` 时返回非 0（静态判定）。

## 安装脚本

`scripts/install.sh` 使用 `PAGELLA_INSTALL_DIR` 指定安装目录（默认 `/usr/local/bin`），
按 `uname -s` / `uname -m` 选择 release asset（Linux x86_64/aarch64、macOS arm64/x86_64、Windows x86_64）。

## 阻塞与下一步

- 本机仅安装 `aarch64-apple-darwin`、`x86_64-apple-darwin`、`aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、`x86_64-pc-windows-msvc`、`wasm32-unknown-unknown`、`aarch64-linux-android`。
- `x86_64-unknown-linux-musl`、`loongarch64-unknown-linux-gnu` 需联网安装 rustup target；
- 麒麟 V10 / 统信 UOS 实机/容器验证需外部环境；交叉编译通过视为等价代码路径。
