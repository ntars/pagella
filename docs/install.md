# 安装指南（Install）

> 适用版本：1.0.0（2026-12-31）

Pagella 是单二进制文件，无运行时依赖、无网络调用、无 Python 依赖。

## Linux

```sh
# 预编译归档（GitHub Release 资产，含 SHA256SUMS 校验）
curl -fsSL https://github.com/ntars/pagella/blob/main/scripts/install.sh?raw=1 | sh
# 或指定版本与安装目录
PAGELLA_VERSION=1.0.0 PAGELLA_INSTALL_DIR=$HOME/.local/bin sh scripts/install.sh
# 仅校验不安装 / 同时验签
sh scripts/install.sh --verify
PAGELLA_SIGNING_PUBKEY=pagella.pub sh scripts/install.sh --verify-sig
```

- 支持的归档：`x86_64-unknown-linux-gnu`、`aarch64-unknown-linux-gnu`；
- 离线/信创环境用静态 musl 版：`bash scripts/build_static.sh x86_64-unknown-linux-musl`；
- 从源码构建：`cargo build --release -p pagella-cli`。

## macOS

```sh
# Apple Silicon / Intel 均有 release 归档（aarch64-apple-darwin / x86_64-apple-darwin）
PAGELLA_VERSION=1.0.0 sh scripts/install.sh
# 或 Homebrew（formula 在 packaging/homebrew/pagella.rb）
brew install ./packaging/homebrew/pagella.rb
# 源码
cargo build --release -p pagella-cli
```

## Windows

```powershell
# PowerShell（Scoop manifest 在 packaging/scoop/pagella.json）
scoop install packaging/scoop/pagella.json
# 或直接下载 release 的 pagella-<版本>-x86_64-pc-windows-msvc.zip 并解压 pagella.exe
```

## Docker / 容器

```sh
bash scripts/build_static.sh x86_64-unknown-linux-musl
docker build -t pagella:test .
docker run --rm pagella:test --version     # → pagella 1.0.0
# 处理工作目录里的文件
docker run --rm -v "$PWD":/work -w /work pagella:test render input.pdf -o out/
```

Dockerfile 基于 `FROM scratch`，只 COPY 静态 musl 二进制（见 `.dockerignore`）。
无 docker 环境时可做结构检查：`bash scripts/lint_packaging.sh`。

## 离线包

```sh
bash scripts/build_offline.sh x86_64-unknown-linux-musl
# → dist/pagella-1.0.0-x86_64-unknown-linux-musl-offline.tar.gz
tar -xzf dist/pagella-1.0.0-x86_64-unknown-linux-musl-offline.tar.gz -C /opt/pagella
/opt/pagella/bin/pagella --version
```

离线包含 `bin/pagella`、`LICENSE`、`README.md`、`docs/`、`examples/`；用于无网/内网/信创环境。

## 信创（麒麟 / 统信 / LoongArch）

- 麒麟 V10 / 统信 UOS：在对应 Linux 环境用 musl 静态二进制（`ldd` 显示 `not a dynamic executable`）或容器内的 `--version` 冒烟；见 `docs/platforms.md`。
- LoongArch64：`cargo check` 通过；需 glibc/musl sysroot 或实机才能链接（阻塞原文见 `docs/platforms.md`）。
- 纯离线：`bash scripts/build_static.sh x86_64-unknown-linux-musl` + `bash scripts/build_offline.sh`。

## 版本管理（pagella-up）

```sh
sh scripts/pagella-up.sh list-remote        # 列出可用版本（GitHub releases）
sh scripts/pagella-up.sh install 1.0.0      # 安装到 ~/.pagella/versions/1.0.0
sh scripts/pagella-up.sh use 1.0.0          # 切换当前版本（~/.pagella/current 符号链接）
sh scripts/pagella-up.sh current            # 打印当前版本
sh scripts/pagella-up.sh list               # 列出已安装版本
```

## Debian / RPM / AUR 打包元数据

`packaging/debian/`（control + install）、`packaging/rpm/pagella.spec`、`packaging/aur/PKGBUILD`、`packaging/homebrew/pagella.rb`、`packaging/scoop/pagella.json`。
`bash scripts/lint_packaging.sh` 校验版本号/资产名/sha256 格式与 Dockerfile 结构。
