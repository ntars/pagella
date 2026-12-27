# 中文编码规范实现（自研）

## GB 18030-2022 / GBK / GB2312

实现：`crates/pagella-encoding`（纯 Rust，无外部编码依赖）。

- 映射数据：`src/tables.rs` 由 `scripts/gen_gb18030_tables.py` 从公开标准映射生成（`TWO_BYTE` 23940 项 + `FOUR_BYTE_RANGES` 207 段）；重新生成 `python3 scripts/gen_gb18030_tables.py`。
- API：
  - `decode_gb18030_one(&[u8]) -> Result<(char, usize), Gb18030Error>`（1/2/4 字节逐字符）；
  - `decode_gb18030_str(&[u8]) -> Result<String, Gb18030Error>`；
  - `encode_gb18030(char) -> Vec<u8>` / `encode_gb18030_str(&str) -> Vec<u8>`（1/2/4 字节，2 字节反查表懒加载）；
  - `decode_gbk(&[u8]) -> Option<char>`、`is_gb2312(&[u8]) -> bool`、`is_valid_gb18030(&[u8]) -> bool`。
- 测试：ASCII 1 字节往返、0x8140→U+4E02 / 0x8141→U+4E04 / 中 0xD6D0 / 国 0xB9FA、4 字节范围（0x81308130→U+0080、U+10000、U+1F600）、混合字符串往返、非法序列拒绝、GBK/GB2312、23940 项全量两字节往返。
- 边界：Big5 未实现（P2 可选）；未接入 CLI 文本解码（后续）。

## 中文字体匹配与缺字（K-05）

实现：`crates/pagella-typeset/src/fontmatch.rs`

- `FontRole { Song, Hei, FangSong, Kai }`；`role_from_name` 支持宋体/黑体/仿宋/楷体与英文名（SimSun/SimHei/FangSong/KaiTi 等）匹配；
- `fallback_chain`：宋→宋/黑/仿宋/楷（其余角色同理，首位为自身）；
- `font_has_glyph`：TrueType `cmap` format 4（BMP）/ format 12（全 Unicode）查找；
- `resolve_glyph`：按 fallback 链首个有字形的字体；`missing_glyphs`：列出缺字集合。

## 自研来源与边界

- GB 18030-2022 映射数据按公开国家标准映射生成自研数据（生成脚本可复现）。
- 缺字 fallback 链（宋→Serif CJK、黑→Sans CJK、仿宋→FangSong、楷→Kai）与 CFF 子集仍待做。


## 自研编码语料与 CLI（K-05）

- `scripts/gen_cn_encoding_corpus.py`：`corpus/cn/encoding/golden_table.tsv`（全部 23,940 条两字节映射 + 四字节区间边界，共 24,318 条）+ 100 份 GB18030 纯文本样本 `sample-NNN.txt` 与 `golden.json`。
- `cargo test -p pagella-encoding golden_table_matches_decode_and_encode` 全量核对解码/回编码一致。
- CLI：`pagella text file.txt|file.gb18030|file.gbk` 按 GB18030 解码输出 UTF-8（`--json` 输出 `pagella.text/v1`）；`pagella convert file.gb18030 -o out.pdf` 经 IR 生成 PDF，`pagella text out.pdf` 无损。
- `scripts/verify_cn_encoding_corpus.py`：100 份样本 × 2 路径（直接解码 + 转 PDF 回抽），0 failures。
