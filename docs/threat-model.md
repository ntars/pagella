# 威胁模型（Threat Model）

> 适用版本：1.0.0（2026-12-31）。资产、信任边界、四类攻击面与缓解措施。

## 资产与边界

| 资产 | 说明 |
| --- | --- |
| 用户文档 | 任意输入字节：PDF / DOCX / XLSX / PPTX / EPUB / OFD / XLS / DOC / PPT / WPS / CAJ 等 |
| 本机文件系统 | CLI 读写的路径（输出目录、临时目录） |
| 签名密钥 | 用户通过参数/环境提供的私钥（不落库、不写入产物） |
| 发布产物与供应链 | Cargo 依赖、GitHub Release 资产、`install.sh` 下载的归档 |

信任边界：**所有输入文档不可信**（畸形、恶意、压缩炸弹、路径穿越）；`serve` 仅监听回环地址；依赖来自 crates.io（`deny.toml` 白名单）。

## 1. 不可信文件解析

| 威胁 | 缓解 |
| --- | --- |
| 内存安全（越界/悬垂/未初始化） | 全 27 个 crate 均 `#![forbid(unsafe_code)]`（2026-12-31 补齐 pagella-cli、pagella-oracle）；解析全部走安全 Rust + `Option`/`Result` |
| 畸形输入崩溃 / panic | 解析器返回 `Result`/`Option` 而非 panic；10 个 fuzz target（`cargo fuzz list`：pdf_lexer、pdf_page_tree、pdf_content、ir、ofd_package、docx_package、epub_package、write_ops、epub_rewrite、oracle_report_json）nightly 各跑 1h；fuzz 崩溃视为发布阻断 |
| 资源耗尽（巨大页/网格/递归深度） | 渲染 DPI 1..=2400；单页光栅上限 120,000,000 像素（超出返回 `Unsupported`）；shading/pattern/soft-mask/Form 递归深度上限 8 |
| 解压炸弹 | zip/flate 由 `zip`/自研 flate 解码，输出长度受结构上限约束（行宽、页尺寸、元素数） |
| XML 外部实体 / XXE | XML 用 `roxmltree`（默认不启用 DTD / 外部实体） |
| 路径穿越（包内路径） | 包内条目按内存条目读取，不按包内路径直接写盘；输出路径由用户显式指定 |
| 表格/文本注入 | 文本只作为数据输出；不执行文档内容；终端控制序列不解释 |
| 无限循环 | 循环均有界（码字数、条目数、位移表）；fuzz 超时由 libFuzzer timeout 捕获 |

## 2. 服务端口（`pagella serve`）

| 威胁 | 缓解 |
| --- | --- |
| 远程利用 | `TcpListener::bind(("127.0.0.1", port))` 仅绑回环；不监听外网 |
| 未授权访问 | `--token` 启用 Bearer 鉴权（无 token 时 401）；未知端点/工具 404 |
| 请求体过大 / 畸形 JSON | 请求体上限、非法 JSON → 400；`serve_smoke.sh` 覆盖 20 并发、非法 JSON、未知端点 |
| 工具注入 | `/mcp` tools 仅暴露只读文档工具（text/info/render 等），不接受任意命令 |

## 3. 依赖供应链

| 威胁 | 缓解 |
| --- | --- |
| 恶意/漏洞依赖 | `cargo deny check`（advisories/bans/licenses/sources）进 CI 与 `make ci`；`deny.toml` 白名单；`THIRD-PARTY.md` 与 `Cargo.lock` 一致 |
| 未固定依赖 | `Cargo.lock` 入库；`cargo build --release --locked`；`scripts/reproducible.sh` 对比两次构建哈希（`--remap-path-prefix`） |
| 发布产物被篡改 | `SHA256SUMS` + `install.sh` 强制校验（mismatch/缺条目 exit 1）+ `--verify`；SBOM（`pagella sbom`，CycloneDX）随 Release 上传 |
| 构建脚本 / proc-macro 滥用 | 依赖白名单最小化；无自研 build.rs 网络访问；`cleanroom_check.sh` 校验无外部二进制调用 |

## 4. 密钥与签名

| 威胁 | 缓解 |
| --- | --- |
| 私钥泄露 / 落盘 | 私钥仅由调用方以参数/环境变量提供，不写入产物或日志；仓库 `corpus-pii-scan.sh` 与 `cleanroom_check.sh` 禁密钥入库 |
| 签名伪造 / 算法降级 | 支持 RSA（PKCS#1 v1.5 / PSS）、ECDSA、国密 SM2；时间戳 RFC 3161；PAdES DSS/VRI；算法由 CMS 中的 OID 显式声明并校验 |
| 重放 / 替换签名 | 签名覆盖字节范围 + `ByteRange` 校验 + `verify-sign` 输出 `valid`；时间戳 `messageImprint` 必须匹配签名摘要 |
| 密钥生成弱随机 | 使用 OS 级随机（`getrandom`，wasm 使用 `js` feature） |

## 不与本模型冲突的已知边界

- 不提供破解加密 PDF / Office 口令的能力（逆向 = 结构解析 + 已知口令下的合法解密）。
- 不把外部 Office / PDF 运行时作为判据（见 `docs/provenance.md`）。
- 无遥测、无云调用（见 `docs/telemetry.md`）。

## 响应

漏洞报告走 GitHub Security Advisories；72 小时内确认、30 天内修复或缓解（见 `SECURITY.md`）。
