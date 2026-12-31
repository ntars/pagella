# 00 安装与首跑

> 中文为先；English summary at the end.

## 安装

见 `docs/install.md`（Linux / macOS / Windows / Docker / 离线包 / 信创）。快速路径：

```sh
cargo build --release -p pagella-cli      # 从源码
./target/release/pagella --version        # → pagella 1.0.0
```

## 首跑

```sh
pagella info corpus/cn/x06/x06-001.pdf            # 页数/版面/加密/元数据
pagella text corpus/cn/x06/x06-001.pdf --json     # 文本 run + 坐标
pagella render corpus/cn/x06/x06-001.pdf -o out/ --dpi 150
pagella bench --suite smoke --json                # 冒烟基准
```

## 命令总览

`render info text diff convert math ocr edit sign tag validate merge split models bench oracle sbom typeset reverse license invoice interop gm ofd serve help`（26 个）。
每个命令都有 `pagella help <cmd>`。

## 退出码

0 成功；1 运行时错误；2 用法错误；3 校验失败（见 `docs/manual/09-troubleshooting.md`）。

---

**English summary**: build with cargo, verify `pagella --version`, then run `info` / `text` / `render` on any PDF. See `docs/install.md` for packaged installs.
