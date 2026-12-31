# HTTP / MCP 接口契约（`pagella serve`）

> 适用版本：1.0.0（2026-12-31）。实现：`crates/pagella-cli/src/serve.rs`。
> 绑定 `127.0.0.1`（回环）仅本机；`Connection: close`，每个连接一个请求-响应。

## 1. 启动与鉴权

```sh
pagella serve --port 8710                 # 无鉴权
pagella serve --port 8710 --token secret  # 需要 Authorization: Bearer secret
```

- 默认端口 `8710`；`--port <port>` 覆盖。
- 设置 `--token` 后，除 `GET /health` 外所有端点都要求 `Authorization: Bearer <token>`
  （大小写前缀 `Bearer`/`bearer` 均可）；缺失或错误 → **401** `{"error":"unauthorized"}`。
- 请求体为 JSON；非法 JSON → **400** `{"error":"invalid JSON: ..."}`。
- 未知端点 / 未知工具 / 未知 MCP 方法 → **404**。
- 响应：`Content-Type: application/json`。

## 2. 端点

| 方法 | 路径 | 请求体 | 响应 |
| --- | --- | --- | --- |
| GET | `/health` | — | `{"status":"ok","version":"1.0.0"}`（唯一免鉴权端点） |
| GET | `/commands` | — | `{"commands":[{"name","usage","summary","milestone"},...]}` |
| POST | `/tool` 或 `/tools/call` | `{"name":"<tool>","arguments":{...}}` | 工具结果 JSON 或 `{"error":"..."}` |
| POST | `/mcp` | JSON-RPC 2.0 `{"jsonrpc":"2.0","id":...,"method":...,"params":...}` | `{"jsonrpc":"2.0","id":...,"result":...}` |

## 3. 工具（`/tool`、`/tools/call`、MCP `tools/list` / `tools/call`）

| 工具 | 参数 | 结果 |
| --- | --- | --- |
| `version` | — | `{"version":"1.0.0"}` |
| `commands` | — | 命令列表（同 `/commands`） |
| `info` | `{"path": "<pdf>"}` | `{"path","pages","encrypted","version"}` |
| `pdf_text` | `{"path": "<pdf>", "page": 1..}` | `{"schema":"pagella.text/v1","pages":[{"page","width","height","spans":[...]}]}` |
| `render_page` | `{"path": "<pdf>", "page": 1.., "dpi": 1..2400}` | `{"path","page","dpi","width","height","png_base64"}` |
| `validate_pdf` | `{"path": "<pdf>", "profile": "basic|pdfa|pdfua|signature"}` | `{"path","profile","valid","issues":[{"code","message","severity"}]}` |
| `math_parse` | `{"latex": "..."}` | `{"tree": "<formula tree debug string>"}` |

- 工具名未知 → 404 `{"error":"unknown tool `<name>`"}`。
- 参数缺失/非法（如 `path` 缺失、`page` 非正整数、文件不存在、解析失败）→ 400 `{"error":"..."}`。
- 失败统一形如 `{"error": "<message>"}`。

## 4. MCP（`POST /mcp`）

- `initialize` → `{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"pagella","version":"1.0.0"}}`
- `notifications/initialized` → `result: null`
- `tools/list` → `{"tools":[ {name, description, inputSchema}, ... ]}`（同上工具表）
- `tools/call` → `{"content":[{"type":"text","text":"<tool result JSON string>"}]}`；
  工具本身失败时直接返回 HTTP 错误响应（400/404）。
- 未知方法 → 404 `{"error":"unknown MCP method `<method>`"}`。

## 5. 并发与性能

- 单线程 accept 循环，逐连接处理（`Connection: close`）；客户端可并发发起，由内核队列排队。
- 实测（MB-03 `serve_concurrent_20`，debug 构建）：20 线程 × 1000 次 `GET /health`，
  0 错误，用时 143 ms，p95 4.53 ms。
- 长跑：`scripts/serve_smoke.sh`（`SERVE_SMOKE_DURATION=60` 实测 60s、5425 次 `/health`、0 失败，
  覆盖无 token 401、20 并发、非法 JSON 400、未知端点/工具 404、`/tool` 与 `/mcp`）。

## 6. 安全边界

- 仅监听 `127.0.0.1`（不对外网暴露）；可选 Bearer token。
- 工具只读本地文件（不执行任意命令、不写文件）。
- 无遥测、无出站网络（见 `docs/telemetry.md`）。
