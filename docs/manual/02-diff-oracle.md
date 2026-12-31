# 02 比对与判据（diff / oracle / interop / bench）

## 像素 diff

```sh
pagella render a.pdf -o a/ --dpi 150
pagella render b.pdf -o b/ --dpi 150
pagella diff a/page-0001.png b/page-0001.png --regions --heatmap --json
pagella diff a.png b.png --mask diffmask.png
```

输出 `pagella.diff/v1`（SSIM、像素差异、区域）。`--region-gap <px>` 合并邻近区域。

## Oracle 判据套件

```sh
pagella oracle list
pagella oracle run --suite cn --json
pagella oracle verify --case <sha256> --manifest corpus/manifest.json
```

- `report@1` 结构与 `diff@1` 见 `docs/oracle-report.md`、`docs/spec/oracle-kit.md`。
- 自研语料与真值：`docs/oracle.md`、`docs/corpus-selfhosted.md`。

## 交换矩阵

```sh
pagella interop --matrix --json       # 25 格往返矩阵（docx↔pdf↔pptx 等）
```

## 基准

```sh
pagella bench --suite smoke --json
pagella bench --list
```

自定义基准接入见 `bench/README.md`；本机性能基线见 `docs/testing.md`。

---

**English summary**: `diff` compares rendered PNGs (SSIM + regions), `oracle` runs self-hosted corpus verdicts (`report@1`), `interop` prints the round-trip matrix, `bench` runs suites with `--json`.
