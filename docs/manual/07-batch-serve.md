# 07 批量与服务（serve）

## 批处理

```sh
for f in docs/*.pdf; do pagella text "$f" --json > "out/$(basename "$f").json"; done
# 或 convert 批处理
for f in *.docx; do pagella convert "$f" -o "out/${f%.docx}.pdf"; done
```

- 并发可用 `xargs -P 4 -I{} ...`；
- 每条命令独立进程，无共享状态；内存峰值见 `docs/testing.md`。

## serve（本地 HTTP/JSON 服务）

```sh
pagella serve --port 8710
pagella serve --port 8710 --token secret     # 需要 Authorization: Bearer secret
curl -s http://127.0.0.1:8710/health
curl -s -H 'Authorization: Bearer secret' http://127.0.0.1:8710/mcp
```

- 只绑定 `127.0.0.1`；未知端点/工具 → 404；非法 JSON → 400；无 token → 401；
- 端点：`/health`、`/tool`、`/mcp`（tools/list）。
- 冒烟脚本：`bash scripts/serve_smoke.sh`（60s 长跑 5425 次请求 0 失败，见 `docs/testing.md`）。

## 另见

- 基准：`pagella bench --suite smoke --json`；
- 常量：`SERVE_SMOKE_DURATION` 控制长跑时长。

---

**English summary**: batch with shell loops or `xargs -P`; `serve` exposes localhost HTTP/JSON + `/mcp` tools (loopback only, optional Bearer token).
