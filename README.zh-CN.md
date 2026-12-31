<div align="center">

  <h1>Pagella</h1>

  [![CI](https://github.com/ntars/pagella/actions/workflows/ci.yml/badge.svg)](https://github.com/ntars/pagella/actions/workflows/ci.yml)
  [![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
  [![MSRV](https://img.shields.io/badge/MSRV-1.85-blue?style=flat-square)](#compatibility)

  **仓库描述**：A CJK-first document engine in one binary: PDF/OFD/DOCX/EPUB read, typeset, write, rasterize | 单二进制中文优先文档引擎：PDF/OFD/DOCX/EPUB 读取、排版、写入与栅格化

  **Topics**：`cjk` · `cli` · `document-engine` · `docx` · `epub` · `mit-license` · `ocr` · `ofd` · `pdf` · `rust` · `typesetting`

  单二进制、MIT 许可的 Rust 文档引擎，处理 PDF、OFD、DOCX 与 EPUB：中文优先排版、PDF 写入与本地文档理解，无 Python、无云端。

  [English](./README.md) | **简体中文**

  [安装](#安装) · [快速开始](#快速开始) · [关键特性](#关键特性) · [已知问题与限制](#已知问题与限制) · [未来路线图](#未来路线图) · [参与贡献](#参与贡献)

</div>

## 项目简介

文档以 PDF、OFD、DOCX、EPUB 与扫描件等形态到达。现有开源工具各覆盖一段链路，且多数引入 Python 运行时、GPU 栈或传染性许可证；现代引擎对中文排版的支持仍不完整。

Pagella 的做法是：一个 Rust 工作区、一套文档 IR、一个 `pagella` 二进制与一个可嵌入库，全部本地运行、MIT 许可：

read（PDF/OFD/DOCX/EPUB/扫描件）→ understand（OCR/版面/表格/公式）→ typeset（clreq/公式）→ write（PDF/OFD 编辑/签章/PDF-UA）→ output（栅格/RIP）

**适用场景**

- 构建本地、离线的文档转换或栅格化流水线
- 需要可复现基准的中文排版与字体度量工作，或把引擎作为库嵌入应用

**不适用场景**

- 所见即所得的办公编辑器、SaaS 产品或浏览器文档应用
- 表格计算、通用 OCR 平台、浏览器引擎，或用当前版本处理不可信生产文档

### 优势与局限

**优势**

| 优势 | 说明 | 验证方式 |
| --- | --- | --- |
| 单二进制，无 Python | CLI 与库均为原生 Rust，无运行时服务 | `cargo run -p pagella-cli -- --version` |
| 宽松许可 | 项目为 MIT；依赖按白名单审计 | `make deny`（`deny.toml`） |
| 基准先行 | 每层都由可执行的基准套件把关 | `make bench` |

**局限**

| 局限 | 影响范围 | 临时规避方式 |
| --- | --- | --- |
| 部分国标/专有格式仍在补齐 | OFD 1.1 全量、CAJ/KDH、CEB/CEBX/SEP 与真扫描 OCR 进行中 | 使用 `docs/api.md` 列出的已支持格式 |
| 尚未发布到包仓库 | 尚无 crates.io / Homebrew / apt / rpm 发布；GitHub Release 已提供 1.0.0 预编译归档、`install.sh` 与 `pagella-up.sh` | 使用 GitHub Release 归档或从源码构建（见安装） |
| 扫描件 OCR 仍为启发式 | 文本层 PDF 可用；纯图像扫描件在补齐中 | 尽量使用文本层 PDF |

## 核心功能

- **CLI 契约**：`pagella --help` 与逐命令帮助打印用法；退出码 `0` 成功、`1` 运行时、`2` 用法、`3` 校验。
- **格式**：DOCX / XLSX / PPTX / XLS / DOC / PPT / EPUB / OFD / UOF / WPS / ET / DPS / CAJ / KDH / CEB / CEBX / SEP / TXT 读取；PDF / DOCX / XLSX / PPTX / EPUB / OFD / UOF / WPS 写出；PDF 栅格化与对比（以 `pagella convert --list` 为准）。
- **中文排版**：clreq 禁则、标点挤压、竖排、ruby 注音、GB/T 9704-2012 公文版式（`typeset`）。
- **密码安全**：SM2/SM3/SM4（纯 Rust）、GM CMS、PDF 国密签名、OFD 国密签章与验签、RFC 3161 时间戳结构。
- **文档理解**：版面分析、文本层 PDF 的 OCR、电子发票 / 电子证照字段抽取。
- **基准框架**：`pagella bench --suite smoke|pdf-render|typeset|ocr --json` 输出 `pagella.bench/v1` 报告。

## 关键特性

### 单二进制 CLI 契约

- **价值**：脚本与 CI 作者无需 Python 运行时即可获得稳定的退出码与帮助文本。
- **实现**：`pagella-cli` 解析参数，并在 `crates/pagella-cli/src/error.rs` 中把错误映射为退出码。
- **差异化**：退出码契约作为公开行为被测试，而非附带的 shell 输出。
- **证据**：`crates/pagella-cli/tests/cli.rs`；运行 `cargo run -p pagella-cli -- --help`。

### 可执行基准框架

- **价值**：每项能力在发布前都必须产出机器可读的分数。
- **实现**：`pagella-bench` 定义 `pagella.bench/v1` 模式、指标、机器信息与用例结果。
- **差异化**：分数在 `bench/README.md` 中记录套件、指标、机器与日期，回归可在评审中可见。
- **证据**：`cargo run -p pagella-cli -- bench --suite smoke --json`；记录结果见 [`bench/README.md`](./bench/README.md)。

## 设计与工程取舍

### Rust 与 `forbid(unsafe_code)`

- **场景**：解析不可信二进制文档，并交付单个静态二进制与库。
- **做法**：Rust edition 2024、MSRV 1.85、工作区 lint `unsafe_code = "forbid"`。
- **原因**：内存安全与跨平台单二进制输出的收益，大于重写 C/C++ 文档库的成本。

### 延迟冻结 IR

- **场景**：五个格式层需要共享一套文档模型。
- **做法**：`pagella-ir` 在 M3 之前保持预冻结；M1/M2 端到端跑通前不设计通用内核。
- **原因**：过早的通用模型会迁就猜测；M3 之后只允许追加可选字段。

### 仅 MIT 的依赖边界

- **场景**：引擎计划被嵌入商业与闭源产品。
- **做法**：`deny.toml` 允许 MIT / Apache-2.0 / BSD / ISC / Unicode / Zlib 类许可并拒绝传染性许可；MuPDF、Ghostscript、Poppler 仅作测试参照，绝不链接。
- **原因**：单一宽松许可让下游采用没有歧义。

## 技术栈与依赖清单

| 类别 | 技术或组件 | 版本约束 | 用途 |
| --- | --- | --- | --- |
| 运行时 | Rust（edition 2024） | MSRV 1.85 | CLI 与库实现 |
| 构建 | Cargo，固定 `stable` 工具链 | `rust-toolchain.toml` | 工作区构建与发布配置 |
| 测试 | `cargo test`、`cargo fmt`、`cargo clippy`、`cargo-deny`、`cargo-fuzz` | CI stable 工具链 | 测试、检查、许可门禁、模糊测试 |
| 运行时依赖 | `serde_json` | 1.0.157 | 基准与 CLI JSON 输出 |
| 运行时依赖 | `sha2` | 0.10.9 | 语料文件哈希 |
| 运行时依赖 | `miniz_oxide` | 0.9.1 | PDF 流中的 Deflate 解码 |
| 运行时依赖 | `ttf-parser` | 0.25.1 | TrueType/OpenType 字体解析与度量 |
| 运行时依赖 | `rsa` | 0.9.10 | PDF RSA/PSS 签名 |
| 运行时依赖 | `aes` / `cbc` | 0.8 | PDF 加密 AES 解密 |
| 运行时依赖 | `zip` | 2.6.1 | OOXML / OFD / EPUB 容器读取 |
| 运行时依赖 | `roxmltree` | 0.20 | OOXML/OFD/EPUB XML 解析 |
| 运行时依赖 | `encoding_rs` / `md5` | — | 编码辅助 |
| 运行时依赖 | `jpeg-decoder` / `justbig2` / `pure_jpeg2k` | — | PDF 图像解码 |

完整许可证文本、版权声明与传递依赖见 [THIRD-PARTY.md](./THIRD-PARTY.md)。

## 安装

环境要求：Rust 1.85 或更新（通过 [rustup](https://rustup.rs) 安装）；macOS、Linux 或 Windows。无需 Python、系统 PDF 库或网络服务。

从源码构建：

```bash
git clone https://github.com/ntars/pagella.git
cd pagella
cargo build --release -p pagella-cli
```

验证安装：

```bash
./target/release/pagella --version
```

输出：

```text
pagella 1.0.0
```

其他安装方式（完整说明见 [docs/install.md](./docs/install.md)）：

- GitHub Release 归档：`sh scripts/install.sh`（`--verify` 校验 SHA-256；`--verify-sig` 配合 `PAGELLA_SIGNING_PUBKEY` 验签）；
- 离线包：`bash scripts/build_offline.sh` → `pagella-<版本>-<target>-offline.tar.gz`（二进制 + LICENSE + docs + examples）；
- 容器：`Dockerfile`（`FROM scratch` + 静态 musl 二进制）→ `docker build -t pagella:test . && docker run --rm pagella:test --version`；
- 打包元数据：`packaging/{homebrew,scoop,debian,rpm,aur}`，`bash scripts/lint_packaging.sh` 校验；
- 版本管理：`sh scripts/pagella-up.sh list-remote | install <版本> | use <版本> | current`；
- 信创：`bash scripts/build_static.sh x86_64-unknown-linux-musl` 产出 musl 静态二进制。

升级：`git pull && cargo build --release -p pagella-cli` 或 `pagella-up.sh use <版本>`。卸载：`cargo clean` 并删除克隆目录。

## 快速开始

运行 M0 smoke 基准并查看 JSON 报告：

```bash
cargo run -p pagella-cli -- bench --suite smoke --json
```

预期输出（单行 JSON，字段有省略）：

```text
{"cases":[{"duration_ms":0.02,"name":"ir.skeleton_roundtrip","passed":true}, ...],"machine":{"arch":"aarch64","cpu_model":"Apple M5 Max",...},"metrics":[{"name":"cases_total","unit":"cases","value":5.0}, ...],"schema":"pagella.bench/v1","suite":"smoke","tool":{"name":"pagella","version":"1.0.0"}}
```

## 配置

M0 不读取任何配置文件或环境变量；选项在命令行传入，并按子命令解析。

| 键 | 类型 | 默认值 | 是否必填 | 取值范围 | 作用 | 示例 |
| --- | --- | --- | --- | --- | --- | --- |
| `--dpi`（`render`） | 数值 | `150` | 否 | 正数 | 输出栅格化分辨率 | `--dpi 300` |
| `--page`（`render`） | 整数 | 全部页面 | 否 | ≥ 1 | 渲染指定的一页（从 1 起） | `--page 2` |
| `--suite`（`bench`） | 字符串 | 无 | 是 | 已注册套件名 | 选择基准套件 | `--suite smoke` |
| `--json`（`bench`） | 开关 | 关闭 | 否 | 开关 | 输出单行 JSON | `--json` |

配置优先级：命令行参数，其次内置默认值。热更新：不适用（无配置文件）。

## API 与模块

公开接口面为 `pagella` CLI（`1.0.0`）。库 API 仍可能调整；命令参考与各 crate 职责见 [docs/api.md](./docs/api.md)。

```text
pagella <command> [options]
```

| 命令 | 里程碑 | 状态 | 用途 |
| --- | --- | --- | --- |
| `render` | M1 | 可用 | 将 PDF 页面栅格化为图像 |
| `info` / `text` / `diff` | M1 | 可用 | 检视、抽取文本、渲染对比 |
| `convert` | M3 | 可用 | 多格式 → PDF/DOCX/PPTX/EPUB/OFD |
| `ocr` | M5 | 可用（文本层） | 版面分析与 OCR |
| `edit` | M2 | 可用 | 对 PDF 应用结构化编辑 |
| `sign` | M2 | 可用（RSA + `--gm`） | PAdES 与国密 PDF 签名 |
| `tag` / `validate` | M2 | 可用 | PDF/UA 标注与配置校验 |
| `merge` / `split` | M2 | 可用 | 合并或拆分 PDF |
| `math` / `typeset` | M4 | 可用 | 公式与 GB/T 9704-2012 公文排版 |
| `gm` / `ofd` | K-03 | 可用 | SM2/SM3/SM4 工具、OFD 签章/验签 |
| `reverse` / `invoice` / `license` / `interop` | K/X/N | 可用 | 结构/加密检视、字段抽取、交换矩阵 |
| `models` | M5 | 可用 | 本地 OCR / 版面模型权重管理 |
| `bench` | M0 | 可用 | 运行基准套件并打印指标 |
| `oracle` / `sbom` | M0 | 可用 | Oracle 报告与 CycloneDX SBOM |
| `serve` | M6+ | 可用 | 可选的仅监听 localhost 的 HTTP/JSON 服务 |

退出码：

| 错误码 | 含义 | 处理方式 |
| --- | --- | --- |
| `0` | 成功 | 继续执行 |
| `1` | 运行时错误（I/O、解析失败、不支持的输入） | 查看 stderr 上的消息 |
| `2` | 用法错误（未知命令、缺失或非法选项） | 修正调用；见 `<command> --help` |
| `3` | 校验或基准门禁未通过 | 查看报告输出 |

限流与配额：不适用；CLI 本地运行，无服务配额。

## 目录结构

```text
pagella/
├── crates/              # 28 个工作区 crate（ir、pdf、ofd、docx、pptx、xlsx、xls、doc、ppt、wps、cfb、encoding、interop、invoice、license、caj、wasm、gm、tsa、epub、typeset、understand、write、render、bench、cli、oracle、capi）
├── docs/ bench/ corpus/ scripts/ fuzz/   # 文档、基准、清单、脚本与模糊测试目标
└── .github/             # CI、夜间模糊测试、发布工作流、Issue/PR 模板
```

## 性能

测试环境：Apple M5 Max，18 个逻辑 CPU，`aarch64-macos`；stable Rust 工具链。

测试方法：`cargo run -p pagella-cli -- bench --suite smoke --json`；分数记录于 [`bench/README.md`](./bench/README.md)。

| 指标 | 数值 | 对比基线 |
| --- | --- | --- |
| `smoke` `pass_rate` | 1.00（5/5 用例） | 首次记录（无先前基线） |
| `smoke` `duration_ms` | 2.64 ms | 首次记录（无先前基线） |

瓶颈分析：smoke 套件仅为框架自检，尚不存在文档处理性能。调优建议：M0 无可调优项；文档各层的性能套件将在 M1、M4 与 M5 加入。

## 安全与隐私

数据收集与存储：无。Pagella 无遥测、运行时无网络调用；文档仅从命令行给出的路径读取，进程以调用用户的文件权限运行，不请求提权。

传输加密：不适用；CLI 为本地工具。计划中的 `serve` 命令仅绑定 localhost。

已知风险：这是 1.0.0 发布构建；部分格式路径（OFD 1.1 全量、真实厂商 CAJ/CEB/SEP 变体、扫描件 OCR）仍在补齐；未经隔离测试请勿用于不可信生产文档。

漏洞上报渠道：通过 GitHub Security Advisories 提交私密报告：<https://github.com/ntars/pagella/security/advisories/new>。安全策略见 [SECURITY.md](./SECURITY.md)。

## 兼容性

| 维度 | 支持范围 | 验证状态 |
| --- | --- | --- |
| 操作系统 | macOS（aarch64、x86_64）、Linux（x86_64、aarch64）、Windows（x86_64） | 构建矩阵已在 CI 配置；运行时测试仅在本地 macOS aarch64 完成 |
| 运行时 | Rust 1.85+（MSRV），edition 2024 | macOS aarch64 上 `cargo test --workspace` 通过 |
| WebAssembly | `wasm32-unknown-unknown` | 编译检查（`make check-wasm`） |
| 浏览器 / 数据库 | 不适用（无浏览器界面、无数据库） | — |

明确不支持：32 位与大端目标、GPU、非标准 PDF 安全处理器与公钥加密。

## 已知问题与限制

**已知问题**

| 问题描述 | 影响范围 | 临时规避方式 | 跟踪链接 |
| --- | --- | --- | --- |
| 真实厂商 CAJ/CEB/CEBX/SEP 变体尚未完整验证（自研 CAJ1/CEB1/CEBX/SEP1 容器可读） | `convert` 对应厂商输入 | 先转为 OFD/PDF/XLSX/PPTX/DOCX | [路线图](#未来路线图) |
| 扫描件 OCR 为启发式 | 纯图像 PDF | 使用文本层 PDF | [路线图](#未来路线图) |

**当前限制**

`doc-ir` v1 已冻结（2026-12-24）；库 API 仍可能在不通知的情况下变更。语料字节不再分发；仅提交哈希清单、模式与来源登记。

**未实现功能**

| 功能 | 状态 | 计划状态 |
| --- | --- | --- |
| OFD 1.1 全量（模板、复合对象、骑缝章） | 部分 | 进行中 |
| 厂商 CAJ/KDH、CEB/CEBX/SEP 全量解析（自研容器已可读） | 部分 | 进行中 |
| 扫描件 OCR（图像→文字） | 启发式 | 进行中 |
| CFF 大字符集子集化、RIP/CMYK、PAdES LTV | 部分 | 计划中 |
| WASM 绑定与浏览器 demo | wasm32 导出与 npm smoke 通过；注册表发布待做 | 计划中 |
| 可复现发布产物 | 1.0.0 归档与可复现构建已记录；注册表流程待做 | 待注册表流程 |

## 更新日志

版本变更遵循语义化版本与 Keep a Changelog 结构；完整记录见 [CHANGELOG.md](./CHANGELOG.md)。预发布版本（`1.0.0-alpha.N`）记录在 `[Unreleased]` 下。

## 未来路线图

> 以下为计划项，不构成交付承诺；实际范围与时间以发布记录为准。

| 计划项 | 状态 | 目标版本 |
| --- | --- | --- |
| M1–M4：PDF 读取/渲染/写入、IR、转换、排版 | 已实现 | 1.0.0 |
| M5：OCR、版面、表格与公式识别 | 文本层与自研中文 OCR 路径已实现；真扫描件部分 | 1.0.x |
| M6+：PDF/UA、OFD 写入/签章、RIP、`serve`、WASM 导出 | 已实现（浏览器 demo/注册表发布待做） | 1.0.x |
| 信创：musl 静态、LoongArch、麒麟/UOS 验证 | musl 静态与目标检查完成；容器/实机验证外部阻塞（K-06） | 1.0.x |

## 参与贡献

- 开发环境搭建：通过 rustup 安装 Rust，然后执行 `cargo build --workspace`；运行 `make ci` 执行全部门禁（`fmt`、`clippy -D warnings`、`test`、`bench`、`deny`）。
- 分支模型：`main` 受保护；在功能分支上开发并提交拉取请求。
- 提交规范：Conventional Commits（`<type>(<scope>): <subject>`）。
- PR 要求：本地通过全部门禁；能力变更需补测试与基准，并更新 `CHANGELOG.md` 的 `[Unreleased]`。
- 行为准则：见 [CODE_OF_CONDUCT.md](./CODE_OF_CONDUCT.md)。
- Issue 模板：见 [.github/ISSUE_TEMPLATE/](./.github/ISSUE_TEMPLATE/)；贡献细则见 [CONTRIBUTING.md](./CONTRIBUTING.md)。

## 许可证

Copyright © 2026 Pagella contributors. Licensed under MIT. 本项目采用 MIT 许可证；完整文本见 [LICENSE](./LICENSE)。

## THIRD-PARTY.md 合规声明

本项目使用第三方组件与材料，其许可证与版权信息摘要见 [THIRD-PARTY.md](./THIRD-PARTY.md)。本章不替代 THIRD-PARTY.md 文件。
