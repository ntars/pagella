# 自研语料与真值体系

本项目的语料、字体与真值均自研生成，不依赖任何境外 Office 套件、境外文档语料或下载权重。目标是自主可控，满足国产化Alternative要求。

## 目录

```
corpus/selfhosted/
  manifest.json               # pagella.corpus/v1，6660 条自研中文文档
  files/<batch>/<fmt>/<category>/*.{docx,xlsx,pptx}
corpus/oracle/<sha256>.json   # 每条语料对应的自研真值表（与源文件哈希绑定）
assets/fonts/PagellaSelfhosted.ttf  # 自研笔画字体（MIT，脚本生成）
```

## 生成（确定性、可复现）

```sh
python3 scripts/gen_selfhosted_corpus.py --root corpus --batch all
python3 scripts/gen_selfhosted_font.py -o assets/fonts/PagellaSelfhosted.ttf
```

生成器仅使用 Python 标准库，从零构造 OOXML 包与中文文本内容：
- 第一批 20 份/格式：docx（公文 7 / 学位论文 7 / 合同 6）、xlsx（财务报表 6 / 台账 7 / 预算与绩效 7）、pptx（汇报 8 / 培训课件 6 / 路演与宣传 6）；
- 第二批 200 份/格式、第三批 2000 份/格式；合计 6660 份，均登记来源 `pagella-selfhosted-generator`、许可 `MIT`、可再分发 `true`；
- 人名、单位、电话均为虚构数据，脱敏扫描 0 命中。

## 自研真值机

不再依赖 Windows / Word / Excel / PowerPoint COM、qpdf 或 veraPDF。每条自研文档生成同哈希绑定的 `corpus/oracle/<sha256>.json`，记录标题、段落、表格行或演示要点。

```sh
cargo run -p pagella-bench --bin pagella-corpus -- \
  verify --manifest corpus/selfhosted/manifest.json --root corpus
python3 scripts/verify_selfhosted_corpus.py --limit 20
```

`verify_selfhosted_corpus.py` 对每份文档执行 `pagella convert` → `pagella text`，并用自研真值逐项校验。Docx 含 CJK 内容时 CLI 自动嵌入 `PagellaSelfhosted.ttf`，`pagella text` 通过 ToUnicode 还原汉字；CJK 折行不再插入连字符。
