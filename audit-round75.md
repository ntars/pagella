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
选"绑定冒烟纳入 CI 门禁"（最高价值：把 4 个已声明完成的绑定的完整性变成可复跑门禁）：
- 红探针：新增 `scripts/verify_bindings.sh`（静态检查 embedding.md 声明的全部绑定入口文件；`--smoke` 额外复跑 C ABI / Go / Node / WASM npm 冒烟，工具链缺失按绑定 SKIP 并打印原因，不静默跳过）。
- 实现：`Makefile` 新增 `verify-bindings` 目标并加入 `ci` 依赖链（994 tests 后约 +14s，纯静态检查；`--smoke` 由 GitHub CI `claims` job 在装好 node/go 工具链后运行）；`verify_claims.sh` §16b 断言 `verify_bindings.sh` 存在且已挂入 `make ci` + GitHub CI `ci.yml`，防止门禁再次漂移。
- 文档：`docs/testing.md` 门禁命令表、`docs/embedding.md`、`docs/index.md`、`CHANGELOG.md` Unreleased 同步更新。
- 验收（本机实测）：`make ci` 全过（994 tests 0 failures，5m05s，含 verify-claims 新增 §16b + verify-bindings）；`make goal-gate` 0 failures（2m06s）；`make cleanroom` 0 violations；`bash scripts/verify_bindings.sh --smoke` 4/4 冒烟通过（C ABI / Go cgo / Node N-API / WASM npm，13.6s，本机有 cc/go/node/npm）。
- 提交 `4d9ea78e` 已推送 origin main；工作区干净。

### 清单更新与下一轮建议
- 待做清单移除：MB-03、WASM npm 包、C ABI / 语言绑定、静态文档站（4 张，均已完成）＋ 本轮新增的绑定冒烟门禁（完成）。
- 新增/更新卡：K-06 维持阻塞（外部容器/实机环境，如实不硬做）。
- 下一轮（item 35）建议：① 若外部环境（docker/qemu/麒麟 UOS 实机/loongarch sysroot）可用，收口 K-06；② 否则转向 README 中仍标"待做"的真实余项——WASM 注册表发布流程、registry 构建流程、1.0.x 信创实机验证，或从竞品复盘（docs/competitive.md）取下一张最高价值卡。
