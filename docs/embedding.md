# 嵌入与集成（Embedding）

> 适用版本：1.0.0（2026-12-31）。当前可用：Rust 库 crate、WASM、`serve` HTTP/MCP、Oracle 判据套件。
> 规划中（MB-06 待做）：C ABI（`pagella-capi`）、Python / Go / Node 绑定、WASM npm 包。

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

## 5. 语言绑定（规划中）

| 绑定 | 状态 |
| --- | --- |
| C ABI（`crates/pagella-capi`、`include/pagella.h`） | 待做（需 `unsafe` FFI，按 ADR 例外） |
| Python（ctypes） | 待做 |
| Go（cgo） | 待做 |
| Node（N-API / WASM npm） | 待做 |
