# 嵌入与集成（Embedding）

> 适用版本：1.0.0（2026-12-31）。当前可用：Rust 库 crate、WASM、`serve` HTTP/MCP、Oracle 判据套件。
> 已提供：C ABI（`pagella-capi`）、Python / Go / Node 绑定、WASM npm 包。

## 1. Rust 库 crate

在 Cargo.toml 里用 path 依赖（工作区内）或 `pagella-*` 包：

```toml
[dependencies]
pagella-pdf = { path = "crates/pagella-pdf" }
pagella-render = { path = "crates/pagella-render" }
pagella-write = { path = "crates/pagella-write" }
pagella-ir = { path = "crates/pagella-ir" }
```

最小示例（读取 PDF → 渲染首页 → 写 PDF）：

```rust
let bytes = std::fs::read("input.pdf").unwrap();
let doc = pagella_pdf::Document::open(bytes).unwrap();
let pages = doc.pages().unwrap();
let rendered = pagella_render::render_page(&doc, &pages[0], 72.0).unwrap();
let png = pagella_render::png::encode_rgb(rendered.width, rendered.height, &rendered.rgb);
std::fs::write("page-1.png", png).unwrap();
```

常用 crate：`pagella-ir`（doc-ir v1）、`pagella-pdf`（解析/文本/图像）、`pagella-render`（栅格化/diff）、
`pagella-write`（写出/签章/表单/附件/校验）、`pagella-typeset`（clreq/公文/公式）、`pagella-oracle`（判据）。
全部 `#![forbid(unsafe_code)]`、纯 Rust、MIT。

## 2. WASM

```sh
bash scripts/build_wasm.sh            # → examples/wasm/pkg/{pagella_wasm.js,.wasm}
python3 -m http.server --directory examples/wasm 8080
# 打开 examples/wasm/smoke.html
```

导出见 `examples/wasm/pkg/pagella_wasm.d.ts`（`version()` 等）。

## 3. `serve`（HTTP / JSON + MCP）

```sh
pagella serve --port 8710 --token secret &
curl -s http://127.0.0.1:8710/health
curl -s -H 'Authorization: Bearer secret' -X POST http://127.0.0.1:8710/tool \
  -d '{"name":"info","arguments":{"path":"input.pdf"}}'
curl -s -H 'Authorization: Bearer secret' -X POST http://127.0.0.1:8710/mcp \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

端点、工具、错误码、鉴权见 `docs/spec/http-api.md`。仅回环、无遥测、无出站。

## 4. Oracle 判据套件

```sh
cargo run -q -p pagella-oracle --example oracle-external-demo
python3 scripts/oracle_kit_report.py result.json -o report.json
bash scripts/verify_oracle_kit.sh
```

`pagella-oracle/report@1`、`diff@1`；接入方法见 `docs/spec/oracle-kit.md`、`docs/spec/oracle-kit-adoption.md`。

## 5. C ABI 与语言绑定

| 绑定 | 状态 | 入口 |
| --- | --- | --- |
| C ABI | 已完成（`crates/pagella-capi`：cdylib/staticlib） | `include/pagella.h`；`pagella_version` / `pagella_text` / `pagella_render` / `pagella_convert` / `pagella_free` |
| Python（ctypes） | 已完成 | `python/pagella/__init__.py`（`version` / `text` / `render` / `convert`） |
| Go（cgo） | 已完成 | `go/pagella/pagella.go`（`Version` / `Text` / `Render` / `Convert`）；`bash scripts/go_smoke.sh` |
| Node（N-API） | 已完成 | `node/index.js` + `node/pagella.c`（`version` / `text` / `render` / `convert`）；`bash scripts/node_smoke.sh` |
| WASM npm 包 | 已完成 | `examples/wasm/pkg/package.json` + `pagella_wasm.js` / `pagella_wasm_bg.wasm` / 类型声明；`scripts/build_wasm.sh` 重新生成 |

```sh
# C smoke
bash scripts/capi_smoke.sh            # 或 make capi-smoke

# Python
PYTHONPATH=python python3 -c "import pagella; print(pagella.version())"

# 绑定门禁（全部）
bash scripts/verify_bindings.sh --smoke   # 或 make verify-bindings
```

`scripts/verify_bindings.sh` 是绑定声明的门禁：静态检查全部入口文件存在；
`--smoke` 额外复跑 C ABI / Go / Node / WASM npm 冒烟，工具链缺失时按绑定
SKIP（打印原因）而非失败。`make ci` 与 GitHub CI `claims` job 均运行该脚本，
避免"已声明完成"漂移出常规门禁（第 75 轮）。

C ABI 示例（`examples/embed/capi_smoke.c`）：`pagella_text(pdf, err, sizeof err)` 返回需 `pagella_free` 的字符串；
`pagella_render(pdf, page, dpi, out_png, err, n)`、`pagella_convert(in, out, "pdf", err, n)` 返回 0 / -1，错误写 `err_buf`。
