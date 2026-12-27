# 竞品与基准复盘

> 节奏：每 4 周刷新一次。首次记录：2026-12-19（Apple M5 Max · aarch64-macos）。
> Updated: 2026-12-27。外部项目状态本轮未联网核查，表中目标列表示仍待下一轮观察；不得据此作发布决策。
> 内部数据来自 `bench/README.md` 与本地质量门禁。

## 1. 本周内部基准快照

| Suite | 指标 | 分数 | 门禁 |
|---|---|---|---|
| `smoke` | pass_rate | 1.00 (5/5) | 必须 1.00 |
| `pdf-render` | pass_rate | 0.9851 (66/67) | 1 例为预期加密（需口令）；畸形 PDF 已可恢复 |
| `pdf-render` | SSIM vs self-frozen baseline | 0.999+（自研基线） | ≥ 0.999 |
| `typeset` | pass_rate | 1.00 (108/108) | 结构/几何断言 |
| `ocr` | pass_rate | 1.00 (5/5) | 指标与吞吐断言 |

质量门禁：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、
`cargo test --workspace`（30 个 `test result: ok` 块）、`make check-wasm` 均通过。

## 2. 竞品监控表

| 对象 | 看什么 | 本轮状态 | 触发动作 | 下次核查项 |
|---|---|---|---|---|
| Oxi / Oxidocs（Ryujiyasu/oxi） | 是否加中文 clreq、OMML、公式 | 本轮未核查（仅观察） | 若已覆盖差异三件套 → 转 OFD / PDF-UA / 签章 | release notes / issue 搜索 |
| F-Office | 是否加中文、公式；是否开源扩展 | 本轮未核查（仅观察） | 同上 | 官网与仓库变更 |
| jubarte | 是否加 PDF 写、表格 | 本轮未核查（仅观察） | 盯 PDF 写入层 | commit 历史 |
| OpenPresent / CasualOffice（OpenDoc/OpenCalc） | 是否扩到 docx 对等、是否中文 | 本轮未核查（仅观察） | 盯 PPTX / 多格式 | 支持格式矩阵 |
| zavora-slide / pptx_engine | 是否进 docx | 本轮未核查（仅观察） | 仅观察 | 依赖与路线图 |
| DocVortex（myhloli） | 是否进 OCR 原生运行时 | 本轮未核查（仅观察） | 与 M5 正面竞争，先看许可与硬件 | 许可、推理依赖 |
| hayro | 是否加写入 / 编辑 | 本轮未核查（ADR-0005 分类为测试参照） | 盯 M2 窗口 | 写入 API 是否出现 |
| pdf-rs | 写入是否复活 | 本轮未核查（仅观察） | 盯 M2 | 维护活跃度 |
| Typst | clreq 缺口是否关闭（issue 8390/8959） | 本轮未核查（仅观察） | 中文排版竞争 | issue 状态 |
| PaddleOCR / MinerU / TurboOCR | 是否出单二进制 / 拿掉 Python | 本轮未核查（仅观察） | 盯 M5 | 分发形态与许可 |

## 3. 决策点（写死）

1. 连续 2 个里程碑没达门禁 → 暂停扩面，收窄到一个场景（公文 / 论文 / 扫描件表格），或换方向。
2. 3 个月内若竞品补齐差异三件套 → 立刻把主线切到仍空的一块（OFD / PDF-UA / 签章）。

## 4. 本轮结论

- 门禁未失败，未触发收窄条件。
- 差异三件套的外部状态没有本轮证据，不触发主线切换。
- 下次复盘必须先把上表的“待核查”替换为带日期与来源链接的事实，再讨论路线调整。
