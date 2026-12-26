# 单位、坐标与度量规范

| 量 | 单位 | 说明 |
|----|------|------|
| 页面尺寸 / bbox | pt（1/72 in） | IR 页面坐标系，原点左上，y 向下 |
| PDF 用户空间 | pt | 原点左下，y 向上；转换时翻转 |
| OOXML twip | 1/20 pt | `w:twips` → pt：除以 20 |
| EMU | 1/12700 pt | `wp:extent` → pt：除以 12700 |
| mm | 1 mm = 72/25.4 pt ≈ 2.8346 pt | 公文版心 156×225mm |
| 字号 | pt | 3 号 = 16pt；2 号 = 22pt；4 号 = 14pt |
| 字距 tracking | pt | IR `Style.tracking` |
| 行高 | 倍数 × font_size | `Style.line_height`（默认 1.2） |
| 行距/网格 | pt | 公文 22 行×28 字、156×225mm 版心 |

## 自研来源与边界

- 单位换算常量来自 SI 定义与 DTP point 定义，自研实现。
- 坐标系约定与 IR 一致（`docs/spec/doc-ir.md`）。
