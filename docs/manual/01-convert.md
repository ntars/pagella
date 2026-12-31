# 01 格式转换（convert / merge / split）

## convert

```sh
pagella convert in.docx -o out.pdf              # 任意支持格式 → PDF / DOCX / PPTX / EPUB / OFD / UOF / WPS
pagella convert in.pdf -o out.docx              # 反向
pagella convert in.epub -o out.pdf
pagella convert --list                           # 输入/输出格式矩阵
pagella convert --list --json                    # pagella.convert-matrix/v1
```

支持输入：docx/xlsx/pptx/epub/ofd/pdf/xls/doc/ppt/uof/wps/ceb/sep/caj 等。
输出由 `-o` 扩展名决定；不支持的扩展名 → 退出码 2（usage）。

## merge / split

```sh
pagella merge a.pdf b.pdf c.pdf -o merged.pdf
pagella split merged.pdf --pages 1-3 -o parts/
pagella split in.pdf --pages 1,3,5 -o parts/
```

## 验证结果

```sh
pagella info out.pdf
pagella text out.pdf | head
pagella validate out.pdf --profile pdfa --json
```

## 提示

- 输入不存在 → 退出码 1；扩展名不支持 → 退出码 2。
- 批量转换：用 shell 循环（`for f in *.docx; do pagella convert "$f" -o "out/${f%.docx}.pdf"; done`）。

---

**English summary**: `convert <in> -o <out>` uses the output extension to pick the writer; `--list --json` prints the matrix; `merge` / `split` combine and split PDFs.
