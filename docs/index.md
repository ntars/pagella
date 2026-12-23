# Pagella 文档站

单二进制、MIT 许可、无 Python、无云的中文优先文档引擎：读取 → 理解 → 排版 → 写入 → 栅格化。

## 导航

- [快速开始](./quickstart.md)：构建、渲染、编辑、验证、基准。
- [CLI 参考](./api.md)：命令、选项、退出码与库 crate 边界。
- [架构](./architecture.md)：目标、边界、工作区划分。
- [doc-ir 规格](./ir.md)：页面、块、行、字形、样式、阅读顺序、公式。
- [基准分数表](../bench/README.md)：各 suite 的 suite / 指标 / 分数 / 机器 / 日期。
- [竞品与基准复盘](./competitive.md)：每 4 周刷新一次的外部状态与触发条件。
- [语料治理](./corpus-governance.md)：来源、许可、哈希、脱敏与审计命令。
- [自研语料与真值体系](./corpus-selfhosted.md)：自研中文语料生成器、自研字体与真值机。
- [CJK 字体度量验证](./typeset-metrics.md)：真实 OFL 字体夹具、推进断言与可复现子集化命令。
- [Oracle 真值机](./oracle.md)：Windows COM 真值流程与许可边界。
- [Oracle 报告 schema](./oracle-report.md)：`pagella-oracle/report@1` 字段。
- [ADR 索引](./adr/README.md)：不可逆决定。

## 当前状态

`1.0.0-alpha.2`（未发布）。渲染与基准可用；转换、OCR、编辑、签章与服务按里程碑推进。
质量门禁：fmt、clippy `-D warnings`、`cargo test --workspace`、wasm32 编译检查。

## 原则

1. 一个仓库、一个文档 IR、一个二进制、一个可嵌入库。
2. 每个能力先有可执行基准，再进入发布。
3. 参照渲染器（MuPDF / PDFKit / Poppler / hayro）只用于测试，不链接进产品。
4. 所有模型权重、字体替代与语料都登记来源、许可与 SHA-256。
