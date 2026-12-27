# CJK 字体度量验证

> Updated: 2026-12-27

## 真实字体夹具

`crates/pagella-typeset/tests/fixtures/noto-sans-cjk-sc-subset.otf` 是从
Noto Sans CJK SC Regular 子集化得到的 OFL-1.1 字体，仅保留 `中文测试排版，。ABC`，
大小约 7 KB。许可全文见同目录 `LICENSE-NOTO.txt`，来源为
`notofonts/noto-cjk` 的 `Sans/OTF/SimplifiedChinese/NotoSansCJKsc-Regular.otf`。

子集化命令（可复现）：

```sh
python3 - <<'PY'
from fontTools import subset
from fontTools.ttLib import TTFont
font = TTFont("NotoSansCJKsc-Regular.otf")
options = subset.Options()
options.name_IDs = ["*"]
options.notdef_outline = True
subsetter = subset.Subsetter(options=options)
subsetter.populate(text="中文测试排版，。ABC")
subsetter.subset(font)
font.save("noto-sans-cjk-sc-subset.otf")
PY
```

## 断言

`pagella-typeset::metrics::ttf_tests::reads_real_cjk_font_metrics` 验证：

- `head.unitsPerEm == 1000`；
- ascender 为正、descender 为负；
- `maxp.numGlyphs > 5`；
- 六个汉字的 em 相对推进均为 `1.0`；
- ASCII `A` 推进在 `0.0` 与 `1.0` 之间。

`read_ttf_metrics` 同时接受 TrueType（`0x00010000`）与 CFF/OTTO（`OTTO`）sfnt 头。

## 边界

自建 `CJK_FONT_METRICS` 表仍是专有字体的参考值；本夹具只证明解析器与
全角推进假设对真实开放 CJK 字体成立，不证明与某一专有字体的逐字一致。
