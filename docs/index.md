# Pagella 文档站

单二进制、MIT 许可、无 Python、无云的中文优先文档引擎：读取 → 理解 → 排版 → 写入 → 栅格化。

## 导航

- [快速开始](./quickstart.md)：构建、渲染、编辑、验证、基准。
- [安装指南](./install.md)：Linux / macOS / Windows / Docker / 离线包 / 信创 / 版本管理。
- [任务手册](./manual/00-install.md)：00 安装与首跑 · 01 格式转换 · 02 比对与判据 · 03 OCR · 04 公文排版 · 05 签章与国密 · 06 逆向与权限 · 07 批量与服务 · 08 嵌入 · 09 排错与错误码
- [FAQ](./faq.md)：25 问（安装/使用/开发/贡献）
- [迁移指南](./migration/word-wps-libreoffice.md)：Word/WPS/LibreOffice → Pagella 20 条命令映射
- [示例工作流](../examples/workflows/README.md)：25 个可一键复跑的 CLI 用例（`python3 scripts/verify_examples.py`）
- [文档站（静态）](./site/index.html)：最小静态页 + `search-index.json`
- [CLI 参考](./api.md)：命令、选项、退出码与库 crate 边界。
- [CLI 契约](./spec/cli.md)：27 命令表、退出码 0/1/2/3、JSON schema 清单、补全与 man。
- [HTTP/MCP 接口契约](./spec/http-api.md)：`pagella serve` 端点、工具、鉴权、错误码、并发。
- [嵌入与集成](./embedding.md)：Rust crate / WASM / serve HTTP/MCP / oracle kit 示例；C ABI 与语言绑定（门禁 `scripts/verify_bindings.sh`）。
- [架构](./architecture.md)：目标、边界、工作区划分。
- [doc-ir 规格](./ir.md)：页面、块、行、字形、样式、阅读顺序、公式。
- [基准分数表](../bench/README.md)：各 suite 的 suite / 指标 / 分数 / 机器 / 日期。
- [竞品与基准复盘](./competitive.md)：每 4 周刷新一次的外部状态与触发条件。
- [语料治理](./corpus-governance.md)：来源、许可、哈希、脱敏与审计命令。
- [自研语料与真值体系](./corpus-selfhosted.md)：自研中文语料生成器、自研字体与真值机。
- [CJK 字体度量验证](./typeset-metrics.md)：真实 OFL 字体夹具、推进断言与可复现子集化命令。
- [Oracle 真值机](./oracle.md)：自研语料 + 自研真值流程与许可边界。
- [Oracle 报告 schema](./oracle-report.md)：`pagella-oracle/report@1` 字段。
- [治理](./governance.md)：角色、决策、RFC 流程（模板在 `docs/rfc/0000-template.md`）。
- [LTS 与支持政策](./lts.md)：1.0 LTS 安全补丁 ≥24 个月、6 个月一个 minor。
- [版本与兼容承诺](./versioning.md)：semver、`doc-ir` v1、`report@1`、HTTP API 弃用流程。
- [发布流程](./release-process.md)：分支、tag、Release、回滚、热修。
- [遥测与联网声明](./telemetry.md)：无遥测、无联网 + 可验证断言。
- [威胁模型](./threat-model.md)：不可信文件解析 / 服务端口 / 依赖供应链 / 密钥四类攻击面与缓解。
- [字体与回退链](./fonts.md)：宋/黑/仿宋/楷角色匹配、缺字回退链、竖排字形、自研字体与 OFL 夹具。
- [可复现构建](./reproducible.md)：`--remap-path-prefix` + 两次独立构建 SHA-256 比对。
- [兼容性矩阵与变更记录](./compatibility.md)：接口/格式兼容承诺与变更。
- [ADR 索引](./adr/README.md)：不可逆决定。

## 当前状态

`1.0.0`（2026-12-31 发布）。核心能力可用：PDF/OFD/DOCX/XLSX/PPTX/EPUB/XLS/DOC/PPT/UOF/WPS/ET/DPS/CAJ/KDH/CEB/CEBX/SEP/TXT 读取与转换（自研 CAJ1/CEB1/CEBX/SEP1 容器与 UOF/WPS 最小包），PDF 渲染/写入/签章/PDF-UA 标注，公文版式与 clreq 排版，国密 SM2/SM3/SM4，电子发票/证照字段抽取；真扫描件 OCR、真实厂商 CAJ/CEB/SEP 全量解析与 CFF 大字符集子集仍在补齐。
质量门禁：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（67 块 / 994 tests）、`make check-wasm`、`scripts/cleanroom_check.sh`、`scripts/pagella_goal_gate.sh`、`scripts/verify_claims.sh`。

## 原则

1. 一个仓库、一个文档 IR、一个二进制、一个可嵌入库。
2. 每个能力先有可执行基准，再进入发布。
3. 参照渲染器（MuPDF / PDFKit / Poppler / hayro）只用于测试，不链接进产品。
4. 所有模型权重、字体替代与语料都登记来源、许可与 SHA-256。
