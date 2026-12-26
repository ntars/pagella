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
| 多数引擎为 M0 桩实现 | 仅 `render` 为 M1 预览；转换、OCR、编辑与签章不可用 | 对简单 PDF 使用 `render`；跟踪里程碑 |
| 尚未发布到包仓库 | 无 `cargo install`、预编译二进制或软件包 | 从源码构建（见安装） |
| 中文排版与 OCR 未实现（M4 / M5） | 中文版面与扫描件处理不可用 | 无；按路线图推进 |

## 核心功能

- **CLI 契约（M0）**：运行 `pagella --help` 或任一子命令 `--help` 会打印用法，并按文档化退出码退出（`0` 成功、`1` 运行时、`2` 用法、`3` 校验）。
- **基准框架（M0）**：运行 `pagella bench --suite smoke --json` 执行 smoke 套件，输出一行 `pagella.bench/v1` JSON 报告，含机器信息与指标。
- **语料工具（M0）**：运行 `pagella-corpus verify|add|scan|stats` 按 `corpus/manifest.json` 校验文档哈希，并在登记前扫描个人信息。
- **PDF 栅格化与写入（M1 预览 / M2 计划）**：`pagella render in.pdf -o out/ --dpi 72` 输出 PNG 页面；`edit|merge|split|sign|validate` 仍按 M2 计划推进。
- **中文排版、公式与 OCR（计划，M4/M5）**：clreq 断行禁则与 OMML/LaTeX 公式；`pagella ocr` 处理扫描件。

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

完整许可证文本、版权声明与传递依赖见 [THIRD-PARTY.md](./THIRD-PARTY.md)。

## 安装

环境要求：Rust 1.85 或更新（通过 [rustup](https://rustup.rs) 安装）；macOS、Linux 或 Windows。无需 Python、系统 PDF 库或网络服务。

目前尚无已发布的二进制或包仓库产物；从源码构建：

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
pagella 1.0.0-alpha.2
```

升级：`git pull && cargo build --release -p pagella-cli`。卸载：`cargo clean` 并删除克隆目录。未发布容器镜像。

## 快速开始

运行 M0 smoke 基准并查看 JSON 报告：

```bash
cargo run -p pagella-cli -- bench --suite smoke --json
```

预期输出（单行 JSON，字段有省略）：

```text
{"cases":[{"duration_ms":0.02,"name":"ir.skeleton_roundtrip","passed":true}, ...],"machine":{"arch":"aarch64","cpu_model":"Apple M5 Max",...},"metrics":[{"name":"cases_total","unit":"cases","value":5.0}, ...],"schema":"pagella.bench/v1","suite":"smoke","tool":{"name":"pagella","version":"1.0.0-alpha.2"}}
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

M0 公开接口面为 `pagella` CLI。库 crate 处于 1.0 前且预冻结状态；命令参考与各 crate 职责见 [docs/api.md](./docs/api.md)。

```text
pagella <command> [options]
```

| 命令 | 里程碑 | M0 状态 | 用途 |
| --- | --- | --- | --- |
| `render` | M1 | 预览（PNG） | 将 PDF 页面栅格化为图像 |
| `convert` | M3 | 桩 | 将 DOCX / EPUB / OFD / 扫描件转为 PDF |
| `ocr` | M5 | 桩 | 对扫描件做版面分析与 OCR |
| `edit` | M2 | 桩 | 对 PDF 应用结构化编辑 |
| `sign` | M2 | 桩 | 应用 PAdES 数字签名 |
| `validate` | M2 | 桩 | 按符合性配置校验文档 |
| `merge` / `split` | M2 | 桩 | 合并或拆分 PDF |
| `models` | M5 | 桩 | 管理本地 OCR / 版面模型权重 |
| `bench` | M0 | 可用 | 运行基准套件并打印指标 |
| `serve` | M6+ | 桩 | 可选的仅监听 localhost 的 HTTP/JSON 服务 |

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
├── crates/              # 25 个工作区 crate（ir、pdf、ofd、docx、pptx、xlsx、xls、doc、ppt、wps、cfb、encoding、interop、invoice、license、gm、tsa、epub、typeset、understand、write、render、bench、cli、oracle）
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

已知风险：除 `render` 外各引擎仍为桩实现，预发布 PDF 渲染器尚未通过 M1 的像素 diff、语料与模糊测试门禁；请勿用当前构建处理不可信生产文档。

漏洞上报渠道：通过 GitHub Security Advisories 提交私密报告：<https://github.com/ntars/pagella/security/advisories/new>。安全策略见 [SECURITY.md](./SECURITY.md)。

## 兼容性

| 维度 | 支持范围 | 验证状态 |
| --- | --- | --- |
| 操作系统 | macOS（aarch64、x86_64）、Linux（x86_64、aarch64）、Windows（x86_64） | 构建矩阵已在 CI 配置；运行时测试仅在本地 macOS aarch64 完成 |
| 运行时 | Rust 1.85+（MSRV），edition 2024 | macOS aarch64 上 `cargo test --workspace` 通过 |
| WebAssembly | `wasm32-unknown-unknown` | 编译检查（`make check-wasm`） |
| 浏览器 / 数据库 | 不适用（无浏览器界面、无数据库） | — |

明确不支持：32 位与大端目标、GPU、带口令加密的 PDF 解密（待定）、Python/Node 绑定。

## 已知问题与限制

**已知问题**

| 问题描述 | 影响范围 | 临时规避方式 | 跟踪链接 |
| --- | --- | --- | --- |
| 除 `bench` 与 `help` 外，各文档引擎命令返回显式桩错误 | 全部格式命令 | 使用 `bench` 与 CLI 契约测试 | [路线图](#未来路线图) |
| 包未发布，无预编译二进制 | 安装 | 从源码构建 | [路线图](#未来路线图) |

**当前限制**

文档 IR 尚未冻结（M3）；库 API 可能在不通知的情况下变更。语料字节不再分发；仅提交哈希清单、模式与来源登记。

**未实现功能**

| 功能 | 未实现原因 | 计划状态 |
| --- | --- | --- |
| PDF 栅格化（`render`） | M1 像素 diff 与模糊测试门禁尚未通过 | 已有预览 |
| PDF 写入、编辑、签章、校验 | 排期 M2 | 计划中 |
| DOCX / EPUB / OFD 读取与 convert | 排期 M3；先冻结 IR | 计划中 |
| clreq 中文排版与公式 | 排期 M4 | 计划中 |
| OCR、版面、表格、公式识别 | 排期 M5 | 计划中 |
| `serve`、PDF/UA、OFD 写入、RIP、WASM 绑定 | 排期 M6+ | 计划中 |

## 更新日志

版本变更遵循语义化版本与 Keep a Changelog 结构；完整记录见 [CHANGELOG.md](./CHANGELOG.md)。预发布版本（`1.0.0-alpha.N`）记录在 `[Unreleased]` 下。

## 未来路线图

> 以下为计划项，不构成交付承诺；实际范围与时间以发布记录为准。

| 计划项 | 状态 | 目标版本 |
| --- | --- | --- |
| M1：PDF 读取 + 栅格化（`render`）、像素 diff 与模糊测试门禁 | 预览推进中 | 1.0.0-alpha.2 |
| M2：PDF 写入、编辑、表单、PAdES 签章、校验 | 计划中 | 1.0.0-alpha.3 |
| M3：doc-ir 冻结 + DOCX / EPUB / OFD 读取、基础 `convert` | 计划中 | 1.0.0-beta.1 |
| M4：clreq 排版、CJK 字体度量、OMML 公式 | 计划中 | 1.0.0-beta.2 |
| M5：OCR、版面、表格与公式识别 | 计划中 | 1.0.0-rc.1 |
| M6+：PDF/UA、OFD 写入/签章、RIP、`serve`、WASM 绑定 | 计划中 | 1.0.0 |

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
