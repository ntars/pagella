# 字体与回退链（Fonts）

> 适用版本：1.0.0（2026-12-31）。实现：`crates/pagella-typeset/src/fontmatch.rs`、`metrics.rs`、`lib.rs`（竖排）。

## 字体角色（FontRole）

`role_from_name(name)` 把中英文字体名映射到四种角色（大小写不敏感、名称含子串即命中）：

| 角色 | 名称匹配示例 | 典型字体 |
| --- | --- | --- |
| 宋体 `Song` | 宋 / song / simsun / songti / stsong | 宋体、思源宋体 |
| 黑体 `Hei` | 黑 / hei / simhei / han sans / noto sans cjk | 黑体、微软雅黑 |
| 仿宋 `FangSong` | 仿宋 / fangsong / fang song / fzfs | 仿宋_GB2312 |
| 楷体 `Kai` | 楷 / kai / kaiti | 楷体 |

## 缺字回退链

`FontRole::fallback_chain()` 返回「首选 → 依次回退」的顺序：

| 首选角色 | 回退顺序 |
| --- | --- |
| 宋体 | 宋 → 黑 → 仿宋 → 楷 |
| 黑体 | 黑 → 宋 → 楷 → 仿宋 |
| 仿宋 | 仿宋 → 宋 → 楷 → 黑 |
| 楷体 | 楷 → 宋 → 仿宋 → 黑 |

相关 API：

- `font_has_glyph(font, ch)`：解析 TrueType/OpenType `cmap`（format 4 / 12）判断是否有该字形；
- `resolve_glyph(fonts, ch)`：按回退链找到第一个含该字形的字体 blob；
- `missing_glyphs(font, text)`：列出主字体缺字（去空白、排序去重）。

## 公文版式用字

GB/T 9704-2012 默认（`crates/pagella-typeset/src/gongwen.rs`）：正文 3 号仿宋 16pt、标题 2 号小标宋 22pt、页码 4 号半角宋体 14pt；15 类公文模板见 `templates/gongwen/*.tpl.json`。

## 竖排字形

- `break_units_vertical(...)`：按列高断行（忽略首行缩进）；
- `vertical_glyph_is_upright(ch)`：判断竖排中保持直立的字形（CJK 表意字等），其余旋转；
- `place_vertical_columns(...)`：竖排字形旋转 + 基线定位；
- 测试：`places_vertical_glyphs_with_rotation_and_baselines`。

## 自研字体与第三方夹具

| 资产 | 许可 | 用途 |
| --- | --- | --- |
| `assets/fonts/PagellaSelfhosted.ttf`（MIT） | 自研 | 随仓库分发、测试与默认回退 |
| `crates/pagella-typeset/tests/fixtures/noto-sans-cjk-sc-subset.otf` | OFL-1.1 | 仅测试夹具（子集），见 `docs/typeset-metrics.md` |

- 度量：`crates/pagella-typeset/src/metrics.rs`（CJK 度量、竖排度量与 OFL 条目匹配）。
- 不链接系统 PDF 库；字体可随包替换；无外部字体下载。

## PDF 写回：缺字降级与 `--font`

- 默认嵌入随包分发的 `assets/fonts/PagellaSelfhosted.ttf`（合成字形子集，当前约 418 字形）。
  `convert` 写 PDF 时，字体 cmap 缺失的字符会各自追加**独立的占位字形**（复用字体的 `.notdef` 占位轮廓，自研字体为空心方框；空白为空白轮廓；全角标点/省略号按全角宽度计），
  并写入对应的唯一 ToUnicode 映射：视觉上是明确的缺字占位，文本层（`pagella text` / 搜索 / 复制）保留原 Unicode 字符，不会把多个缺字都串成同一个字符。
- CFF/OTF（`OTTO`）字体无法扩展 glyf 字形表，缺字回退到 `.notdef` 并映射为 `U+FFFD`；需要完整字形时请使用覆盖目标字符的字体。
- 正式排版/出图可用 `pagella convert <in> -o out.pdf --font <path-to-ttf-or-otf>` 嵌入调用方提供的 CJK 字体（纯 Rust 解析与子集化，不上传、不下载；带内嵌图片的 CFF/OTF 组合暂不支持）。
- 红探针：`crates/pagella-cli/tests/cli.rs::convert_preserves_missing_cjk_characters_in_text_layer` 断言
  `中文测试 罕见汉字 龘 𠀀` 转换后的 `pagella text` 逐字保留；`crates/pagella-write/src/embed_font.rs` 单测断言缺字 gid 互不相同且 ToUnicode 正确。

## 自检

```sh
cargo test -p pagella-typeset
cargo test -p pagella-write
cargo test -p pagella-cli convert_preserves_missing_cjk_characters_in_text_layer
```
