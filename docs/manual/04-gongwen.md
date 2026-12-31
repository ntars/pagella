# 04 公文排版（typeset / 模板）

## 版面规范

遵循 GB/T 9704-2012：版心、页边距、字体字号、标题层级、成文日期等。
模板在 `templates/gongwen/*.tpl.json`；`pagella typeset --template <id> <in.md> -o out.pdf`。

## 用法

```sh
pagella typeset --template gongwen-notice notice.md -o notice.pdf
pagella validate notice.pdf --profile gongwen --json
```

- 模板 id：`pagella typeset --help` 列出当前可用模板（通知/请示/报告/批复/决定/意见/函/纪要 等）。
- 输入为 Markdown（一级标题/正文/落款等）。
- 校验：`--profile gongwen` 输出 `pagella.validate/v1`（valid/errors）。

## 中文排版要点（clreq）

- 标点挤压（行首/行尾禁则）、中西混排间距、断行禁则；
- 竖排 / ruby 注音见 `bench --suite cn` 与 `docs/spec/cn-typeset.md`；
- 字体：`PagellaSelfhosted.ttf` + CJK 度量回退（`docs/typeset-metrics.md`）。

## 排错

| 现象 | 处理 |
| --- | --- |
| 模板不存在 | 检查 `templates/gongwen/` 下文件名（不带 `.tpl.json`） |
| 校验不通过 | `validate --profile gongwen --json` 看 errors |

---

**English summary**: `typeset --template <id>` renders a Markdown official document to PDF per GB/T 9704-2012; `validate --profile gongwen` checks it.
