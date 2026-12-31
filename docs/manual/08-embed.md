# 08 嵌入（WASM / 库 crate / oracle 适配）

## WASM

```sh
bash scripts/build_wasm.sh           # → examples/wasm/pkg/{pagella_wasm.js,.wasm}
python3 -m http.server --directory examples/wasm 8080
# 在浏览器里试 examples/wasm/smoke.html
```

导出：`version()`、`base64`/转换等函数（见 `examples/wasm/pkg/pagella_wasm.d.ts`）。

## 库 crate

| crate | 用途 |
| --- | --- |
| `pagella-ir` | doc-ir v1 模型与读写合同 |
| `pagella-pdf` | PDF 解析/内容流/图像/字体 |
| `pagella-write` | PDF 写入、签章、表单、校验 |
| `pagella-render` | 栅格化、diff |
| `pagella-typeset` | clreq/公文/公式 |
| `pagella-ofd` / `pagella-docx` / `pagella-epub` / `pagella-xlsx` … | 各格式读写 |
| `pagella-oracle` | 判据套件（`report@1` / `diff@1`） |

`cargo doc --workspace --no-deps` 生成文档；API 边界见 `docs/api.md`。

## Oracle 适配器（K7 套件外供）

```sh
cargo run -q -p pagella-oracle --example oracle-external-demo
python3 scripts/oracle_kit_report.py result.json -o report.json
```

见 `docs/spec/oracle-kit.md` 与 `docs/spec/oracle-kit-adoption.md`。

---

**English summary**: embed via WASM (`examples/wasm`), the `pagella-*` crates, or the oracle kit (`report@1`).
