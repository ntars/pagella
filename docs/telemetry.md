# 遥测与联网声明

> 适用版本：1.0.0（2026-12-31）

## 声明

- **无遥测**：产品不收集、不上报任何使用数据、崩溃数据或设备信息。
- **无联网**：产品运行（CLI / 库 / WASM / `serve`）不发起任何出站网络请求；`serve` 只监听本机地址，由用户自行暴露。
- **无云依赖**：OCR、转换、排版、签章全部本地完成；无外部服务调用。
- **语料/字体**：仓库内语料与字体为自研或可直接再分发（见 `docs/corpus-governance.md`、`docs/provenance.md`）。

## 可验证的断言

```sh
# 1) 工作区依赖里没有网络客户端（reqwest/ureq/hyper/...）
grep -nE '(^|[[:space:]])(reqwest|ureq|hyper|surf|isahc|attohttpc|curl)[[:space:]]*=' Cargo.toml Cargo.lock && exit 1 || true

# 2) 源码里没有硬编码的外部 URL 请求（仅允许文档/注释/测试数据中的链接）
grep -rn "http://\|https://" --include='*.rs' crates/ | grep -v 'test' | grep -v '//' | head

# 3) cleanroom 检查（无外部二进制调用）
bash scripts/cleanroom_check.sh
```

`scripts/verify_claims.sh` 断言 #9 会检查工作区依赖中没有网络客户端 crate。

## 例外

- 安装脚本 `scripts/install.sh` 会从 GitHub Releases 下载产物（这是安装行为，不是产品运行时）。
- 构建/测试会访问 crates.io / GitHub（开发者行为）。
