# 测试与覆盖率（W-21）

## 测试分布（2027-01-01）

`cargo test --workspace`：**67 个 `test result: ok` 块，996 tests，0 失败**（2027-01-01 第 77 轮实测）。

| crate | `#[test]` 数 | 备注 |
|-------|-------------|------|
| pagella-pdf | 214 | lexer/parser/content/filters/images/fonts/geom |
| pagella-cli | 162 | 集成测试（CLI 全命令） |
| pagella-write | 142 | PDF 写、签名、PDF/UA、validate |
| pagella-render | 111 | 光栅化、diff、type1/image |
| pagella-typeset | 72 | clreq/禁则/ruby/gongwen/math/vertical |
| pagella-understand | 59 | OCR、layout、tensor |
| pagella-docx | 45 | OOXML 读/写 |
| pagella-bench | 20 | bench/corpus |
| pagella-ofd | 14 | 读/写/签章/验证 |
| pagella-epub | 14 | container/OPF/css/write |
| pagella-ir | 16 | IR/golden/source/spec |
| pagella-gm | 12 | SM3/SM4/SM2/CMS |
| pagella-oracle | 11 | report/diff/adapters |
| pagella-xlsx | 45 | 读 + 公式 + 集成测试 |
| pagella-encoding | 8 | GB18030 全码点表 |
| pagella-doc | 6 | Word97 |
| pagella-wps | 4 | UOF/WPS |
| pagella-tsa | 4 | RFC 3161 DER |
| pagella-ppt | 4 | PowerPoint97 |
| pagella-invoice | 4 | 发票字段 |
| pagella-caj | 4 | CAJ1 合成容器 |
| pagella-wasm | 3 | base64 / WASM 导出 |
| pagella-license | 3 | 证照字段 |
| pagella-interop | 4 | 交换矩阵 |
| pagella-cfb | 3 | CFB 容器 |
| pagella-xls | 2 | BIFF8 |
| pagella-pptx | 8 | PresentationML |

## 覆盖率门禁

CI 的 `coverage` job 运行：

```sh
cargo llvm-cov --workspace --lcov --output-path lcov.info --fail-under-lines 60
```

- 最低门槛：**总行覆盖率 ≥ 80%**（MB-07 起从 60% 提到 80%，`coverage_gate.sh` 与 CI 同步）；每次改动后记录实测值（本地下文）。
- 本地无 `cargo-llvm-cov` 时以 `cargo test --workspace` 全绿作为最低门禁。
- 红探针：人为删除某 crate 的测试 → 覆盖率低于门槛时 CI 失败。
- **2026-12-31 实测**（`bash scripts/coverage_gate.sh`，cargo llvm-cov 表格）：
  **区域 84.62%（71803 中 11045 未覆盖）、函数执行 77.62%（5352 中 1198 未执行）、行 84.78%（57159 中 8701 未覆盖）**。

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
make verify-bindings
```

- `bash scripts/test_install.sh`：`install.sh` 的安装流 / `--verify` / `--verify-sig`（openssl 签名）/ SHA256SUMS 与 .sig 篡改 / 缺失条目 / 未知选项 共 9 条断言（R-01 + MB-07，file:// mock release）。
- `bash scripts/reproducible.sh`：两次独立 release 构建的 SHA-256 比对（2026-12-31：同 hash，见 `docs/reproducible.md`）。
- `bash scripts/capi_smoke.sh`（`make capi-smoke`）：编译 `examples/embed/capi_smoke.c` 链接 `libpagella_capi`，验证 version/text/render/错误路径。
- `bash scripts/go_smoke.sh`（`make go-smoke`）：`go test ./...`（cgo 绑定 version/text/render/convert）。
- `bash scripts/node_smoke.sh`（`make node-smoke`）：cc 构建 N-API addon 并跑 `node/smoke.js`。
- `bash scripts/wasm_npm_smoke.sh`（`make wasm-npm-smoke`）：`build_wasm.sh` → `npm pack` → 临时目录 `npm install` → Node ESM 调 `version()` / `text_extract()`。
- `bash scripts/verify_bindings.sh`（`make verify-bindings`，在 `make ci` 与 GitHub CI `claims` job 内）：绑定声明门禁（第 75 轮）——静态检查 `docs/embedding.md` 声明的全部绑定入口文件；`--smoke` 额外复跑 C ABI / Go / Node / WASM npm 冒烟，工具链缺失按绑定 SKIP（打印原因），不静默跳过。
- `bash scripts/lint_packaging.sh`：packaging 元数据（homebrew/scoop/debian/rpm/aur）+ Dockerfile + docs/install.md 版本/资产名/sha256 格式校验。
- `bash scripts/test_packaging.sh`：lint + offline tarball 解包运行 + pagella-up（mock list-remote/install/current/list）共 6 断言。
- `python3 scripts/verify_examples.py`：跑 `examples/workflows/*.sh`（≥20 个，当前 25 个），全过退出 0。
- `bash scripts/gen_completions.sh --check`：shell 补全（docs/completions/pagella.{bash,zsh,fish}）与 `pagella --help` 命令表一致；`mandoc docs/man/pagella.1` 可渲染 man 页。
- `python3 scripts/gen_site_index.py`：从 docs markdown 生成 `docs/site/search-index.json`（当前 64 条）。
- `bash scripts/sign_artifacts.sh <dir>` / `bash scripts/verify_artifacts.sh <dir> <pubkey>`：SHA256SUMS 的 openssl 签名与验签（MB-07）。
- `bash scripts/workflows_cn.sh`：11 条中文端到端工作流（U6）。CLI 输出先落文件再 `grep -q`（避免 `set -o pipefail` 下 `grep -q` 提前退出造成 SIGPIPE 141 的间歇失败）。
- `bash scripts/verify_oracle_kit.sh`：K7 外部接入门禁（U7）。2026-12-31 第 48 轮实测：toy 内核 3 例经 `pagella oracle run --suite toy --cases examples/toy-kernel/cases --adapter examples/toy-kernel/toykv.py --golden examples/toy-kernel/golden --json` 3/3 pass；红探针 golden 偏差 1.0 → fail 且退出码 3；适配器缺 `metrics`/非数字 → 退出码 1（`=== Summary: 0 failure(s) ===`）。

## Fuzz targets (W-19)

`fuzz/fuzz_targets/` 共 10 个：`pdf_lexer`、`pdf_page_tree`、`pdf_content`、`ir`、`ofd_package`、`docx_package`、`epub_package`、`write_ops`、`epub_rewrite`、`oracle_report_json`（2026-12-31 新增 2 个）；
`nightly-fuzz.yml` 矩阵覆盖全部 10 个 target（各 1h）。本地 `cargo +nightly check --manifest-path fuzz/Cargo.toml` 通过；`cargo fuzz list` 10 行。
1h 持续运行记录见下文 `write_ops` 的 2026-12-27 记录；其余 target 待 nightly 跑后补充。

## OCR 难例语料（MB-10）

- 生成：`python3 scripts/gen_ocr_hard_corpus.py` → `corpus/cn/ocr-hard/`（100 个合成难例 PNG：旋转 ±5°/±15°、轻微模糊、红章遮挡、表格线、噪声）。
- 校验：`python3 scripts/verify_ocr_hard_corpus.py` → `verify_ocr_hard: 100/100 cases ok (>=100 required)`。
- License：`python3 scripts/gen_cn_license_corpus.py` → 6 kinds（营业执照、身份证、发票、电子合同、软件许可证、技术专利）。



- 生成：`python3 scripts/gen_realistic_corpus.py` → `corpus/realistic/`（60 份：docx/xlsx/pptx/pdf/ofd 各 12；docx 含页眉页脚+表格，xlsx 含多表+冻结窗格+合并单元格+公式，pdf 双栏）。
- 校验：`python3 scripts/verify_realistic_corpus.py` → **60/60 cases ok**（sha256 匹配、convert 成功、页数 ≥1）。
- golden：`corpus/realistic/golden.json`（schema `pagella.realistic-golden/v1`）。
- `pagella bench --suite realistic --json`（2026-12-31）：5 例全过 —— docx/xlsx/pptx/pdf/ofd 各 12 cases 解析成功，23.2 ms。
- `pagella oracle run --suite realistic --json`（2026-12-31）：**60 例全过**（`<fmt>-real-NN`，5 格式 × 12；每例 metrics cases=1 failures=0）。

## OCR 难例指标（MB-10）

- `pagella bench --suite cn --json`（2026-12-31）：3 例全过 —— `cn.ocr_scanned_corpus`（20 例 CER 0.0006）、**`cn.ocr_hard_corpus`（100 例，deskew 后 CER 0.0228 ≤ 0.05，pages/s 3.38）**、`cn.clreq_baseline_20`。
- 红探针：去掉 deskew（`deskew_gray`）→ 旋转样本 CER 3.7369，远超 0.05 门限。

## 规模与长稳（MB-03）

- `make scale` / `python3 scripts/bench_gate.py --scale --json`（2027-01-01 第 67 轮实测，debug 构建）：

| case | elapsed | RSS | 说明 |
| --- | --- | --- | --- |
| `pdf_100mb` | 8507.49 ms | 205.22 MB | 100MB 单页 PDF 的 `text`（流式输出，不再聚合全部 span） |
| `xlsx_100k_rows` | 2180.54 ms | 156.02 MB | 100k 行 xlsx `convert` → pdf（DOM 提前释放、行值 move、layout 不建 glyph） |
| `xlsx_multisheet_100k_rows` | 3639.96 ms | 158.22 MB | 4 sheets × 25k 行（含 3D 公式）`convert` → pdf（按需读取并释放 XML + 被引用表预扫描） |
| `docx_2000_pages` | 50.81 ms | 22.11 MB | 2000 段 docx `convert` → pdf |
| `ofd_500_files` | 3687.83 ms | — | 500 个 OFD 逐件 `reverse inspect` |
| `serve_concurrent_20` | 118.36 ms | — | 20 并发 1000 请求 `/health`，0 错，p95 3.74 ms |
| `rss_peak_mb` | — | **205.22 MB** | 最大子进程 RSS（第 53 轮 718.86 MB → 第 54 轮 205.09 MB → 第 66 轮 230.38 MB → 第 67 轮 231.05 MB → 第 68 轮 224.73 MB → 第 69 轮 205.08 MB → 第 70 轮 205.22 MB） |

- 内存优化（第 54 轮）：`pagella text` 纯文本路径改用 `visit_page_text_with_document` 流式输出（不再把 140 万 span 全存 `Vec`）；`decode_stream_owned` 避免未过滤流二次整块复制；PDF writer `build_layout_line` 不再为每字符建 `Glyph`；xlsx reader 在构建行/块前释放 XML DOM 并 move 网格值。
- `--scale` 默认 RSS 门限 `DEFAULT_SCALE_MAX_RSS_MB = 300.0`（`--max-rss-mb` 可覆盖）；红探针：`python3 scripts/bench_gate.py --scale --json --max-rss-mb 100` → `rss_peak_mb 205.1 exceeds 100.0` 退出 1（`--max-rss-mb 0` 同样退出 1）。

- `make stress` / `bash scripts/stress.sh`（2026-12-31）：1000 次 convert 0 失败（7s）；serve 200 次 `/health` 0 失败，fd 8 → 8（无增长）；临时文件不累积。
- **1h 长跑（2026-12-31）**：`STRESS_DURATION=3600 bash scripts/stress.sh` → `convert_loop: duration=3600s, iterations=389628, 1 failed, 3600s`；serve 200 请求 0 失败，fd 8 → 8。唯一失败发生在 17:26:38（同日该时刻 `target/debug/pagella` 被重新构建，二进制被替换），其余 389,627 次成功。随后 `stress.sh` 改为先将二进制快照到临时目录再运行（副本不受重建影响）。
- **干净 1h 复跑（快照修复后，2026-12-31 18:01–19:01）**：`convert_loop: duration=3600s, iterations=361137, 0 failed, 3600s`；`serve_requests: 200 requests, 0 failed; fds before=8 after=8`；`PASS stress (no failures, no fd growth)` rc=0。
- `pagella bench --suite scale --json`（in-process，2026-12-31，debug）：6 例全过 —— pdf_content_stream_1mb 1.84ms、ir_pdf_100_pages 3.56ms、ir_docx_2000_blocks 22.18ms、ir_ofd_100_pages 7.84ms、ir_epub_500_blocks 1.07ms、ir_pptx_100_blocks 2.18ms（总 38.69ms）。
- 红探针：`--p95-ms 0` 或 `--max-rss-mb 0` → `bench_gate.py --scale` 退出 1（阈值判定生效）。
- CI：`.github/workflows/scale.yml`（每周日 03:17 UTC + 手动 dispatch）构建 release 二进制并运行 `bench_gate.py --scale` 与 `scripts/stress.sh`（周级阻断）。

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

- `bash scripts/fuzz_1h.sh <target>`：MB-07 1h fuzz 记录脚本（`FUZZ_DURATION=3600`），输出到 `fuzz/artifacts/<target>.log`；10 个 target（pdf_lexer / pdf_page_tree / pdf_content / ir / ofd_package / docx_package / epub_package / write_ops / epub_rewrite / oracle_report_json）。
- **`pdf_lexer` 1h 运行（2026-12-31 18:25–19:25）**：`FUZZ_DURATION=3600 bash scripts/fuzz_1h.sh pdf_lexer` → **58,842,032 runs，0 crash**（cov 392 / ft 2626 / corp 1260，exit 0，artifacts 空）。
- 注：`fuzz_1h.sh` 早期版本带 `-runs=0`（libFuzzer 仅验证语料，约 3s 结束），已删除该参数使 `-max_total_time` 生效。
