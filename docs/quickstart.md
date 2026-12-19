# 快速开始

## 构建

需要 Rust 1.85+（见 `rust-toolchain.toml`）。

```sh
git clone https://github.com/ntars/pagella.git
cd pagella
cargo build --release -p pagella-cli
./target/release/pagella --version
```

## 渲染 PDF

```sh
pagella render input.pdf -o pages/ --dpi 150
pagella render input.pdf -o page-1/ --dpi 150 --page 1
pagella render encrypted.pdf -o pages/ --password 'secret'
```

输出为 `page-NNNN.png`；可用 `--format raw` / `--format jpeg` 输出原始 RGB 或 JPEG。

## 编辑与验证

```sh
pagella edit input.pdf --ops edits.json -o edited.pdf
pagella validate edited.pdf --profile pdfa
pagella tag input.pdf -o tagged.pdf --lang zh-CN
pagella sign input.pdf --cert cert.pem --key key.pem -o signed.pdf
```

`validate` 的 profile 为 `basic` / `pdfa` / `pdfua` / `signature`。退出码见 [CLI 参考](./api.md)。

## 转换与理解

```sh
pagella convert input.docx -o output.pdf
pagella ocr scan.pdf -o notes.md --lang zh-CN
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
```

基准分数与机器信息记录在[分数表](../bench/README.md)；Oracle schema 见 [oracle-report.md](./oracle-report.md)。

## 质量门禁

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
make check-wasm
```
