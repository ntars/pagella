# 信创与平台矩阵（K-06）

验证日期：2026-12-31（第 45 轮复核；`bash scripts/check_platforms.sh` / `make platforms` 自动复跑；Release 资产见 `docs/acceptance.md`）。所有命令在仓库根执行；`uname -m` 为构建机架构。

2026-12-31 复核摘要：

- `bash scripts/check_platforms.sh` → **7/7 PASS**（host `aarch64-apple-darwin`；x86_64-linux-gnu、aarch64-linux-gnu、x86_64-pc-windows-msvc、wasm32、x86_64-linux-musl、loongarch64-linux-gnu、loongarch64-linux-musl）。
- `bash scripts/build_static.sh x86_64-unknown-linux-musl` → 重产 `target/x86_64-unknown-linux-musl/release/pagella`（6,537,136 bytes，sha256 `534a544c2c20ebbe40fda7a0443a10bee1a2beef055c4dcd05fa3e4169a9804e`，`file` → `ELF 64-bit LSB pie executable, x86-64 ... static-pie linked, stripped`）。
- Release run `52976342511` 产出 5 平台单文件归档 + `SHA256SUMS` + `RELEASE_NOTES.md` + `sbom.cdx.json`（8 个资产，见 `docs/acceptance.md`）。
- 本机 `command -v docker podman qemu-system-x86_64` 无输出（rc=1）：**本机无容器运行时**，麒麟 V10 / 统信 UOS 未验证。
- loongarch64 两个 target 已安装且 `cargo check` PASS；链接缺 glibc/musl sysroot / 需实机，未产出可运行二进制（原文见下）。

| 平台 / 目标 | 状态 | 命令 | 产物 | 实测记录（2026-12-31） |
|-------------|------|------|------|------|
| macOS arm64（本机） | ✅ 已验证 | `uname -m`；`sw_vers`；`git clone --branch 1.0.0 /Users/ntars/Documents/Github/pagella /tmp/p100 && cd /tmp/p100 && make ci` | 干净克隆原生 `target/debug/pagella`（macOS arm64） | `uname -m` → `arm64`；macOS 27.3（26C62）；`make ci` rc=0（889 passed / 0 failed；goal gate U1–U7 全 PASS；详见 `docs/acceptance.md` §4） |
| Linux x86_64（glibc） | ✅ 交叉 check + Release 资产 | `cargo check --workspace --target x86_64-unknown-linux-gnu`；Release matrix 构建 | `pagella-1.0.0-x86_64-unknown-linux-gnu.tar.gz`（3,012,606 B，sha256 `71d2608aa207cec46d0f42471503801c44a61b87e6fe57a1207db6ffa0bbfc1a`） | 21:49 `scripts/check_platforms.sh` PASS；Release run 52976342511 `build (ubuntu-latest, x86_64-unknown-linux-gnu)` success |
| Linux aarch64（glibc，鲲鹏/飞腾通用 ABI） | ✅ 交叉 check + Release 资产 | `cargo check --workspace --target aarch64-unknown-linux-gnu`；Release matrix 构建（`gcc-aarch64-linux-gnu`） | `pagella-1.0.0-aarch64-unknown-linux-gnu.tar.gz`（2,764,551 B，sha256 `61c25c39789c8daee88d97d89cd7b6c90ff9cfcc1f9aa3fa7f6b096a71da7bda`） | 21:49 `check_platforms.sh` PASS；Release run 52976342511 `build (ubuntu-latest, aarch64-unknown-linux-gnu)` success |
| Windows x86_64（MSVC） | ✅ 交叉 check + Release 资产 | `cargo check --workspace --target x86_64-pc-windows-msvc`；Release matrix 构建 | `pagella-1.0.0-x86_64-pc-windows-msvc.zip`（2,954,682 B，sha256 `567105ebf88298a9e828302cfd31c3c0fe25581fd4ca96221491580cff0ad971`） | 21:49 `check_platforms.sh` PASS；Release run 52976342511 `build (windows-latest, x86_64-pc-windows-msvc)` success |
| WASM32 | ✅ 编译 | `cargo check --workspace --target wasm32-unknown-unknown`（`make check-wasm`）+ `bash scripts/wasm_size_gate.sh target/wasm32-unknown-unknown/release/pagella_wasm.wasm` | CI 构建 `target/wasm32-unknown-unknown/release/pagella_wasm.wasm`（体积门禁通过） | 21:49 `check_platforms.sh` PASS；CI run 52976333552 `wasm` job success |
| Linux x86_64（musl 静态） | ✅ 已重产静态 ELF（macOS 主机不可执行） | `bash scripts/build_static.sh x86_64-unknown-linux-musl`；`file target/x86_64-unknown-linux-musl/release/pagella`；`shasum -a 256 ...` | `target/x86_64-unknown-linux-musl/release/pagella`：6,537,136 B，sha256 `534a544c2c20ebbe40fda7a0443a10bee1a2beef055c4dcd05fa3e4169a9804e`，`ELF 64-bit LSB pie executable, x86-64, static-pie linked, stripped` | 21:58 重产（`rust-lld` 交叉链接，`PASS: static ELF (no dynamic interpreter)`）；CI run 52976333552 `platforms` job 在 Ubuntu 上 `ldd` 无 `libc.so` 并运行 `--version` success |
| 麒麟 V10 / 统信 UOS | ⚠️ 阻塞（需 Linux 容器/镜像或实机） | `command -v docker podman qemu-system-x86_64`；容器复跑命令见下 | 无产物（本机无容器运行时，不安装） | 21:51 实测 `command -v docker podman qemu-system-x86_64` 无输出（rc=1）：**本机无容器运行时**；未验证，不冒充 |
| LoongArch64 / 海光 | ⚠️ 交叉 check PASS；链接阻塞（需 sysroot / 实机） | `cargo check --workspace --target loongarch64-unknown-linux-gnu`（及 `loongarch64-unknown-linux-musl`）；链接命令与报错见下 | 无可运行二进制（`cargo check` 通过；`rust-lld: error: unable to find library -lm` / `-ldl` / `-lc`） | 21:49 `check_platforms.sh` 两 target PASS；链接失败原文见下，标注「需实机」 |

## 静态单二进制

```sh
bash scripts/build_static.sh x86_64-unknown-linux-musl
# 2026-12-31 21:58 实测输出：
# built target/x86_64-unknown-linux-musl/release/pagella
# --- file ---
# target/x86_64-unknown-linux-musl/release/pagella: ELF 64-bit LSB pie executable, x86-64, version 1 (SYSV), static-pie linked, stripped
# PASS: static ELF (no dynamic interpreter)
# note: cross-built ELF cannot execute on Darwin; run it on the target Linux host
# 产物：6,537,136 bytes；sha256 534a544c2c20ebbe40fda7a0443a10bee1a2beef055c4dcd05fa3e4169a9804e
# Linux 主机复跑：ldd target/x86_64-unknown-linux-musl/release/pagella → not a dynamic executable
```

当主机不是 Linux 时，`scripts/build_static.sh` 自动设置 `CARGO_TARGET_<TRIPLE>_LINKER` 为
`$(rustc --print sysroot)/lib/rustlib/<host>/bin/rust-lld`，并用 `file` 判定
`statically linked|static-pie linked`；Linux 主机仍用 `ldd` 检查无 `libc.so` 依赖。
跨平台构建的 ELF 无法在 macOS 上执行，`--version` 自检需在目标 Linux 主机运行（CI `platforms` job 已在 Ubuntu 上执行）。

## 安装脚本

`scripts/install.sh` 使用 `PAGELLA_INSTALL_DIR` 指定安装目录（默认 `/usr/local/bin`），
按 `uname -s` / `uname -m` 选择 release asset（Linux x86_64/aarch64、macOS arm64/x86_64、Windows x86_64）。
2026-12-31 对真实 GitHub Release `1.0.0` 实测：`PAGELLA_INSTALL_DIR=/tmp/pbin PAGELLA_VERSION=1.0.0 sh scripts/install.sh` → 校验并安装成功，`/tmp/pbin/pagella --version` → `pagella 1.0.0`；篡改 SHA256SUMS 一位 → rc=1（详见 `docs/acceptance.md` §3）。

## 阻塞原文（2026-12-31 本机采集）

本机为 macOS arm64，未安装容器/虚拟机工具：

```sh
$ command -v docker podman qemu-system-x86_64
$ echo $?
1
```

麒麟 V10 / 统信 UOS 镜像与 debian:10/alpine 实机验证无法在此主机执行。可复跑命令（需 Linux 主机/镜像 / 容器运行时）：

```sh
# Debian 10 / Alpine 容器内验证 musl 静态二进制（宿主有 docker 时）
docker run --rm -v "$PWD/target/x86_64-unknown-linux-musl/release/pagella:/pagella:ro" debian:10 sh -c '/pagella --version; ldd /pagella'
docker run --rm -v "$PWD/target/x86_64-unknown-linux-musl/release/pagella:/pagella:ro" alpine:3.20 sh -c '/pagella --version'
# 麒麟 V10 / UOS：在对应镜像内 cargo test --workspace / ldd target/debug/pagella
```

loongarch64 交叉链接（本机实测，sysroot 缺失，**需实机**）：

```sh
# 0) target 已安装（2026-12-31 `rustup target list --installed` 包含两者），check 通过：
cargo check --workspace --target loongarch64-unknown-linux-gnu
cargo check --workspace --target loongarch64-unknown-linux-musl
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

缺口：loongarch64 的 glibc/musl sysroot（或 loongarch 实机）不在本仓库内；`cargo check` 通过（`scripts/check_platforms.sh` 7/7 PASS）视为等价代码路径，无 loongarch 可运行二进制记录（需实机）。

## 阻塞与下一步

- 已安装并可 `cargo check`：`x86_64-unknown-linux-gnu`、`aarch64-unknown-linux-gnu`、`x86_64-pc-windows-msvc`、`wasm32-unknown-unknown`、`x86_64-unknown-linux-musl`、`loongarch64-unknown-linux-gnu`、`loongarch64-unknown-linux-musl`（`scripts/check_platforms.sh` 全 PASS）。
- `x86_64-unknown-linux-musl` 已重产静态单二进制（`scripts/build_static.sh`，`rust-lld` 交叉链接，`file` 校验 static-pie，sha256 `534a544c...`）。
- loongarch64 两个 target 可交叉 check，但链接需 glibc/musl sysroot（或 cross 工具链 / 实机），当前 `rust-lld` 报 `unable to find library -lc`，未产出可运行二进制（需实机）。
- 麒麟 V10 / 统信 UOS 实机/容器验证需外部环境（本机无容器运行时）；交叉编译与 5 平台 Release 归档已产出，但实机运行未验证。
