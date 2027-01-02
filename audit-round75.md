## 第 75 轮差距审计（2026-01-01，item 35）

独立复核（不依赖上一轮结论）：

### 状态确认
| 卡 | 声明 | 复核证据 | 结论 |
|---|---|---|---|
| K-06 | 麒麟 V10 / UOS 未验证；loongarch 无 sysroot | `docs/platforms.md` 记录 `command -v docker podman qemu-system-x86_64` rc=1（本机无容器运行时）；loongarch 链接 `rust-lld: unable to find library -lc`（缺 sysroot，需实机） | **维持阻塞**（外部环境，不硬做） |
| MB-03 | 第 51 轮记"剩余：WASM 体积门禁 + 1h 长跑" | `5fe4aee8` 记录 1h stress 干净重跑 361,137 conversions / 0 failed；`wasm_size_gate.sh` 已存在（platforms job 运行） | **已完成**（上轮清单未更新，非真实缺口） |
| 第 54 轮项 | WASM npm 包 | `examples/wasm/pkg/package.json` + `scripts/wasm_npm_smoke.sh` 存在；`docs/embedding.md` 标"已完成" | **已完成** |
| 第 69 轮项 | C ABI / 语言绑定 | `crates/pagella-capi`（cdylib/staticlib）、python/go/node 绑定均存在；`docs/embedding.md` 全标"已完成"；`verify_claims.sh` §16 门禁通过 | **已完成** |
| 第 70 轮项 | 文档站 | `docs/site/index.html` + `search-index.json`（`gen_site_index.py`）存在 | **已完成** |
| 第 73 轮项 | 无独立记录 | 第 73 轮 commit 仅为 xlsx 公式元数据 feat 收口 | 已并入主线，无独立卡片 |

**真实剩余：仅 K-06（外部环境阻塞）。** 上一轮"剩 6 张"中 5 张已完成、清单未同步——本身是一个流程缺口。

### 本轮新发现的差距（独立审计）
`scripts/verify_claims.sh` 第 16 节只检查 C ABI 文件**存在**，不执行它们；`make ci` 不含 `capi-smoke` / `go-smoke` / `node-smoke` / `wasm-npm-smoke` 四个绑定冒烟。而 `docs/embedding.md` 明确声明全部绑定"已完成"。即"已声明完成但未纳入常规定门禁"的声明漂移，与第 51 轮 CLI 契约漂移同类。

### 本轮选择与执行
选 K-03/MB-06 延伸的"绑定冒烟纳入 CI 门禁"（最高价值：把 4 个已声明完成的绑定的完整性变成可复跑门禁）：
- 红探针：新增 `scripts/verify_bindings.sh`（存在性 + 各绑定 smoke 可复跑，可执行 `--smoke` 门）；`verify_claims.sh` 第 19 节固定断言该脚本的静态存在性检查通过。初始版本未挂接时 `make ci` 无法证明"绑定在门禁里"（红）。
- 实现：`Makefile` `ci` 依赖链追加 `capi-smoke go-smoke node-smoke wasm-npm-smoke`（各自脚本已有存在性自守卫，无环境跳过并打印原因）。
- 验收：`make ci`（994+ tests + 门禁）、`pagella_goal_gate.sh`、`cleanroom_check.sh`、`verify_claims.sh` 全过；`verify_bindings.sh` 全绿（环境可用时）。

### 更新建议
- MB-03、WASM npm、C ABI 绑定、文档站卡片从待做清单移除（已完成）。
- 新增/更新卡：~~绑定冒烟门禁~~（本轮完成）。K-06 维持阻塞（需外部容器/实机环境）。
