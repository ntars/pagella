# 03 OCR 与版面 / 票据 / 证照

## OCR

```sh
pagella ocr scan.png -o scan.md
pagella ocr scan.png -o scan.json --json
pagella ocr scan.png -o scan.md --coordinates     # 带 HTML bbox 注释
pagella ocr vertical.png --vertical -o v.md       # 竖排右起
pagella ocr scan.pdf -o scan.md --lang zh
```

阈值与环境：无云、无网络；模型权重由 `pagella models` 管理（`pull` / `verify` / `inspect`）。

## 发票与证照字段

```sh
pagella invoice extract corpus/cn/invoice/invoice-001.xml --json
pagella license extract corpus/cn/license/license-001.xml --json
```

- 发票（VAT 电子发票）：发票号码/代码/金额/税率/日期等。
- 证照：名称/统一社会信用代码/有效期限等。

## 版面与坐标

- `--coordinates` 输出 `<div data-bbox="...">` 注释；`--json` 输出 `pagella.ocr/v1`。
- 版面（标题/正文/表格/公式）结果进入 `ocr.json` 的块列表。

## 常见问题

| 现象 | 处理 |
| --- | --- |
| 输出为空 | 确认图像非空白/非纯色；尝试 `--lang zh` |
| 竖排乱序 | 加 `--vertical` |
| 扫描 PDF 输出缺失 | 先 `pagella render` 或直接把 PDF 交给 `ocr` |

---

**English summary**: `ocr <scan>` writes Markdown or `pagella.ocr/v1` JSON; `--vertical` for vertical columns; `invoice`/`license` extract structured fields.
