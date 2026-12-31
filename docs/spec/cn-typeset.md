# 中文排版规范实现（自研）

## 公文版式（GB/T 9704-2012）

- 实现：`crates/pagella-typeset/src/gongwen.rs`（纯 Rust，自研数值来自公开规范）
- 15 类模板：`templates/gongwen/*.tpl.json`（通知/通报/报告/请示/批复/函/纪要/决定/命令/公告/通告/议案/公报/决议/指示）
- 核心参数：
  - A4 210×297mm；版心 156×225mm（左边距 28mm、天头 37mm）
  - 22 行 × 28 字；行距 = 225mm/22 ≈ 28.99pt；字距 = 156mm/28 ≈ 15.80pt
  - 正文 3 号仿宋 16pt；标题 2 号小标宋 22pt；页码 4 号半角宋体 14pt
  - 页码单页右、双页左
- 断言：`gongwen::tests` 3 项校验版心/行距/字距/字号/模板唯一性/页码左右交替。

## clreq 禁则与标点挤压

`pagella-typeset` 实现 clreq 基准页与禁则规则（`crates/pagella-typeset/tests/clreq_baseline.rs` 3 项），包括标点挤压、避头尾断行、中西文混排、网格吸附。

## 自研来源与边界

- 数值参数来自 GB/T 9704-2012 与 W3C CLReq 公开规范；自研实现，不贴标准正文。
- 公文版式为自研模板，无第三方字体/模板拷贝。
