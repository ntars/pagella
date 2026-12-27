# 快速开始

> Updated: 2026-12-27

## 构建

需要 Rust 1.85+（见 `rust-toolchain.toml`）。

```sh
git clone https://github.com/ntars/pagella.git
cd pagella
cargo build --release -p pagella-cli
./target/release/pagella --version
```

## 安装预编译二进制

```sh
curl -fsSL "https://github.com/ntars/pagella/blob/main/scripts/install.sh?raw=1" | sh
```

## 渲染 PDF

```sh
pagella render input.pdf -o pages/ --dpi 150
pagella render input.pdf -o page-1/ --dpi 150 --page 1
pagella render encrypted.pdf -o pages/ --password 'secret'
```

输出为 `page-NNNN.png`；可用 `--format raw` / `--format jpeg` 输出原始 RGB 或 JPEG。

## 检视与对比

```sh
pagella info input.pdf --json
pagella text input.pdf --json
pagella diff reference.png actual.png --regions --heatmap --mask diff.png --json
```

`info` 输出 `pagella.info/v1`（版本、页数、页面尺寸、加密状态、Info 元数据）；
`text` 输出 `pagella.text/v1`；`diff` 输出 `pagella.diff/v1`（SSIM、像素差、区域与热力图）。

## 编辑与验证

```sh
pagella edit input.pdf --ops edits.json -o edited.pdf
pagella validate edited.pdf --profile pdfa
pagella tag input.pdf -o tagged.pdf --lang zh-CN
pagella sign input.pdf --cert cert.pem --key key.pem -o signed.pdf
```

`validate` 的 profile 为 `basic` / `pdfa` / `pdfua` / `signature`；加 `--json` 输出 `pagella.validate/v1`，加密 PDF 可加 `--password <pw>`。退出码见 [CLI 参考](./api.md)。

## 转换与理解

```sh
pagella convert input.docx -o output.pdf
pagella convert input.docx -o output.pptx
pagella ocr scan.pdf -o notes.md --lang zh-CN
pagella ocr scan.pdf -o ocr.json --json
pagella models verify --name <model>
```

转换支持 DOCX / XLSX / PPTX / EPUB / OFD；模型只使用本地文件与显式哈希校验。

## Oracle 与基准

```sh
pagella bench --list
pagella bench --suite typeset --json
pagella oracle run --suite smoke --json
pagella oracle diff --kind docx --golden golden.json --actual actual.json --json
pagella sbom --lock Cargo.lock -o bom.json
pagella serve --port 8710 --token <token>
```

基准分数与机器信息记录在[分数表](../bench/README.md)；Oracle schema 见 [oracle-report.md](./oracle-report.md)。

## 质量门禁

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
make check-wasm
```
