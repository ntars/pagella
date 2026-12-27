# 测试与覆盖率（W-21）

## 测试分布（2026-12-27）

`cargo test --workspace`：**64 个 `test result: ok` 块，519 tests，0 失败**（2026-12-28 实测）。

| crate | `#[test]` 数 | 备注 |
|-------|-------------|------|
| pagella-typeset | 62 | clreq/禁则/ruby/gongwen/math/vertical |
| pagella-write | 83 | PDF 写、签名、PDF/UA、validate |
| pagella-cli | 85 | 集成测试（CLI 全命令） |
| pagella-render | 28 | 光栅化、diff、type1/image |
| pagella-understand | 50 | OCR、layout、tensor |
| pagella-pdf | 42 | lexer/parser/content/filters/images |
| pagella-docx | 22 | OOXML 读/写 |
| pagella-gm | 12 | SM3/SM4/SM2/CMS |
| pagella-bench | 12 | bench/corpus |
| oracle | 8 | report/diff/adapters |
| pagella-epub | 8 | container/OPF/css/write |
| pagella-encoding | 7 | GB18030 全码点表 |
| pagella-ir | 7 | IR/golden/source/spec |
| pagella-ofd | 5 | 读/写/签章/验证 |
| pagella-tsa | 4 | RFC 3161 DER |
| pagella-xlsx | 4 | 读 + 公式 |
| pagella-cfb | 3 | CFB 容器 |
| pagella-doc | 3 | Word97 |
| pagella-invoice | 3 | 发票字段 |
| pagella-license | 3 | 证照字段 |
| pagella-interop | 2 | 交换矩阵 |
| pagella-ppt | 2 | PowerPoint97 |
| pagella-pptx | 2 | PresentationML |
| pagella-wps | 2 | UOF/WPS |
| pagella-xls | 2 | BIFF8 |
| pagella-caj | 4 | CAJ1 合成容器 |
| pagella-wasm | 1 | base64 / WASM 导出 |

## 覆盖率门禁

CI 的 `coverage` job 运行：

```sh
cargo llvm-cov --workspace --lcov --output-path lcov.info --fail-under-lines 60
```

- 最低门槛：**总行覆盖率 ≥ 60%**；每次改动后记录实测值（本地下文）。
- 本地无 `cargo-llvm-cov` 时以 `cargo test --workspace` 全绿作为最低门禁。
- 红探针：人为删除某 crate 的测试 → 覆盖率低于门槛时 CI 失败。

## 语料回归

- `python3 scripts/verify_selfhosted_corpus.py --format all --batch all --limit 0 --json`
  → 6660/6660（2026-12-27 实测，约 1m27s）。
- `scripts/oracle_sensitivity.py` → 10 mutations, 0 failures。
- `scripts/verify_cn_invoice.py` 30/30、`scripts/verify_cn_license.py` 20/20。

## 门禁命令

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
make check-wasm
make cleanroom
make goal-gate
make verify-claims
```

## Fuzz targets (W-19)

`fuzz/fuzz_targets/` 共 8 个：`pdf_lexer`、`pdf_page_tree`、`pdf_content`、`ir`、`ofd_package`、`docx_package`、`epub_package`、`write_ops`；
`nightly-fuzz.yml` 矩阵覆盖全部 8 个 target。本地 `cargo check --manifest-path fuzz/Cargo.toml` 通过。
1h 持续运行记录待 nightly 跑后补充。

## 性能与内存基线（W-18）

`python3 scripts/bench_gate.py`：100 页文本 PDF 的 text/info/render 计时与 max RSS；
2026-12-27 实测：text 9.21ms、render 36.24ms、info 5.41ms，max RSS 9.88MB。

## serve 长跑（W-16）

`SERVE_SMOKE_DURATION=60 bash scripts/serve_smoke.sh`：2026-12-27 实测 60s 长跑、5425 次 /health 请求、0 失败；
同时覆盖无 token 401、20 并发、非法 JSON 400、未知端点/工具 404、/tool 与 /mcp。

## Fuzz 运行记录（W-19，2026-12-27）

- nightly 工具链 `1.103.0-nightly` 安装完成；`cargo fuzz` 8 个 target 可构建。
- `write_ops` 20s smoke：271,244 runs，0 crash，cov 292 ft 471。
- 1h 运行：`cd fuzz && RUSTUP_TOOLCHAIN=nightly cargo fuzz run write_ops -- -max_total_time=3600`，2026-12-27 23:21–2026-12-28 00:21 完成：**44,960,596 runs，0 crash**（cov 292 / ft 491，corp 75/2780b，exit 0，artifacts 空）。
