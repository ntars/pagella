# 信创与平台矩阵（K-06）

验证日期：2026-12-31（`bash scripts/check_platforms.sh` / `make platforms` 自动复跑；K-06 补齐 musl 静态构建与 loongarch 交叉 check）。所有命令在仓库根执行；`uname -m` 为构建机架构。

2026-12-31 复核：`bash scripts/check_platforms.sh` → 7/7 **PASS**（x86_64-linux-gnu、aarch64-linux-gnu、x86_64-pc-windows-msvc、wasm32、x86_64-linux-musl、loongarch64-linux-gnu、loongarch64-linux-musl）；CI 新增 `platforms` job（`.github/workflows/ci.yml`：check 矩阵 + `scripts/build_static.sh x86_64-unknown-linux-musl` + `ldd` 无 `libc.so` + 运行 `--version`）。容器/实机部分仍未验证，见下「阻塞原文」。

| 平台 / 目标 | 状态 | 命令 | 记录 |
|-------------|------|------|------|
| macOS arm64（本机） | ✅ 已验证 | `uname -m` → `arm64`；`cargo test --workspace` | `sw_vers` → macOS 27.3（Build 26C62）；2026-12-28 复跑 529 tests |
| Linux x86_64（glibc） | ✅ 交叉编译 | `cargo check --workspace --target x86_64-unknown-linux-gnu` | exit 0，2026-12-28 复跑 `scripts/check_platforms.sh` PASS |
| Linux aarch64（glibc，鲲鹏/飞腾通用 ABI） | ✅ 交叉编译 | `cargo check --workspace --target aarch64-unknown-linux-gnu` | exit 0，2026-12-28 复跑 PASS |
| Windows x86_64（MSVC） | ✅ 交叉编译 | `cargo check --workspace --target x86_64-pc-windows-msvc` | exit 0，2026-12-28 复跑 PASS |
| WASM32 | ✅ 编译 | `cargo check --workspace --target wasm32-unknown-unknown`（`make check-wasm`） | exit 0，2026-12-28 复跑 PASS；`getrandom` 启用 `js` feature |
| Linux x86_64（musl 静态） | ✅ 已构建静态 ELF | `bash scripts/build_static.sh x86_64-unknown-linux-musl` | `rustup target add x86_64-unknown-linux-musl` 后经 `rust-lld` 交叉链接：`target/x86_64-unknown-linux-musl/release/pagella` 6.1M，`file` → `ELF 64-bit LSB pie executable, x86-64 ... static-pie linked`，无动态解释器（macOS 上不能执行，需 Linux 实机运行） |
| 麒麟 V10 / 统信 UOS | ⚠️ 需 Linux 容器或镜像 | 在镜像中 `cargo test --workspace` / `ldd target/debug/pagella` | 尚未在本机验证，见下「阻塞」 |
| LoongArch64 / 海光 | ⚠️ 交叉 check 通过，链接阻塞 | `cargo check --workspace --target loongarch64-unknown-linux-gnu`（及 `loongarch64-unknown-linux-musl`） | 两个 target 已安装，`scripts/check_platforms.sh` PASS；链接需 glibc/musl sysroot（rust-lld 报 `unable to find library -lc`），无交叉系统库/实机，未产出可运行二进制 |

## 静态单二进制

```sh
rustup target add x86_64-unknown-linux-musl
bash scripts/build_static.sh x86_64-unknown-linux-musl
# Linux 主机：ldd target/x86_64-unknown-linux-musl/release/pagella  → not a dynamic executable
# macOS 主机：脚本自动用工具链自带 rust-lld 交叉链接，并用 `file` 校验 static-pie
./target/x86_64-unknown-linux-musl/release/pagella --version
```

当主机不是 Linux 时，`scripts/build_static.sh` 自动设置 `CARGO_TARGET_<TRIPLE>_LINKER` 为
`$(rustc --print sysroot)/lib/rustlib/<host>/bin/rust-lld`，并用 `file` 判定
`statically linked|static-pie linked`；Linux 主机仍用 `ldd` 检查无 `libc.so` 依赖。
跨平台构建的 ELF 无法在 macOS 上执行，`--version` 自检需在目标 Linux 主机运行。

## 安装脚本

`scripts/install.sh` 使用 `PAGELLA_INSTALL_DIR` 指定安装目录（默认 `/usr/local/bin`），
按 `uname -s` / `uname -m` 选择 release asset（Linux x86_64/aarch64、macOS arm64/x86_64、Windows x86_64）。

## 阻塞原文（2026-12-31 本机采集）

本机为 macOS arm64，未安装容器/虚拟机工具（`command -v docker podman qemu-system-x86_64` 均无输出），
麒麟 V10 / 统信 UOS 镜像与 debian:10/alpine 实机验证无法在此主机执行。可复跑命令（需 Linux 主机/镜像）：

```sh
# Debian 10 / Alpine 容器内验证 musl 静态二进制（宿主有 docker 时）
docker run --rm -v "$PWD/target/x86_64-unknown-linux-musl/release/pagella:/pagella:ro" debian:10 sh -c '/pagella --version; ldd /pagella'
docker run --rm -v "$PWD/target/x86_64-unknown-linux-musl/release/pagella:/pagella:ro" alpine:3.20 sh -c '/pagella --version'
# 麒麟 V10 / UOS：在对应镜像内 cargo test --workspace / ldd target/debug/pagella
```

loongarch64 交叉链接（本机实测，sysroot 缺失）：

```sh
# 1) 默认 linker（host cc）:
cargo build --release -p pagella-cli --target loongarch64-unknown-linux-gnu
#   error: linking with `cc` failed: exit status: 1
#   ld: unknown options: --no-rosegment --as-needed -Bstatic -Bdynamic --eh-frame-hdr -z --gc-sections -z -z --strip-all
# 2) rust-lld（同 musl 静态构建的交叉 linker）:
HOST="$(rustc -vV | awk '/^host:/ {print $2}')"
CARGO_TARGET_LOONGARCH64_UNKNOWN_LINUX_GNU_LINKER="$(rustc --print sysroot)/lib/rustlib/$HOST/bin/rust-lld" \
  cargo build --release -p pagella-cli --target loongarch64-unknown-linux-gnu
#   rust-lld: error: unable to find library -lm
#   rust-lld: error: unable to find library -ldl
#   rust-lld: error: unable to find library -lc
```

缺口：loongarch64 的 glibc/musl sysroot（或 loongarch 实机）不在本仓库内；`cargo check` 通过（`scripts/check_platforms.sh` 7/7 PASS）视为等价代码路径，无 loongarch 可运行二进制记录。

## 阻塞与下一步

- 已安装并可 `cargo check`：`x86_64-unknown-linux-gnu`、`aarch64-unknown-linux-gnu`、`x86_64-pc-windows-msvc`、`wasm32-unknown-unknown`、`x86_64-unknown-linux-musl`、`loongarch64-unknown-linux-gnu`、`loongarch64-unknown-linux-musl`（`scripts/check_platforms.sh` 全 PASS）。
- `x86_64-unknown-linux-musl` 已产出静态单二进制（`scripts/build_static.sh`，`rust-lld` 交叉链接，`file` 校验 static-pie）。
- loongarch64 两个 target 可交叉 check，但链接需 glibc/musl sysroot（或 cross 工具链 / 实机），当前 `rust-lld` 报 `unable to find library -lc`，未产出可运行二进制。
- 麒麟 V10 / 统信 UOS 实机/容器验证需外部环境；交叉编译通过视为等价代码路径。
