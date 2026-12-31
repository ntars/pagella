# 常见问题（FAQ）

> 中文优先；每问一句答。命令均为仓库内可复跑示例。

## 安装与构建

**Q1. 需要什么环境？**
Rust 1.85+（rustup 安装），macOS / Linux / Windows；无 Python、无系统 PDF 库、无网络依赖（运行期）。

**Q2. 怎么安装？**
源码构建 `cargo build --release -p pagella-cli`，或 `docs/install.md` 里的 release 归档 / 离线包 / Docker / 包管理器。

**Q3. 有 Docker 镜像吗？**
有 `Dockerfile`（`FROM scratch` + 静态 musl 二进制）：`docker build -t pagella:test . && docker run --rm pagella:test --version`。

**Q4. 能在信创（麒麟/UOS/LoongArch）上跑吗？**
musl 静态二进制可产（`bash scripts/build_static.sh x86_64-unknown-linux-musl`）；麒麟/UOS 需实机验证，LoongArch 需 sysroot——见 `docs/platforms.md`。

**Q5. 怎么升级/卸载？**
源码 `git pull && cargo build --release -p pagella-cli`；版本管理 `scripts/pagella-up.sh use <ver>`；卸载 `cargo clean` 或删安装目录。

## 使用

**Q6. 支持哪些格式？**
`pagella convert --list` 查看输入/输出矩阵（DOCX/XLSX/PPTX/EPUB/OFD/PDF/XLS/DOC/PPT/UOF/WPS/CEB/SEP/CAJ 等）。

**Q7. 怎么把 docx 转成 pdf？**
`pagella convert in.docx -o out.pdf`。

**Q8. 怎么抽取 PDF 文本？**
`pagella text in.pdf --json`（带坐标的 run 列表）。

**Q9. 怎么获取页面信息？**
`pagella info in.pdf --json`（版本/页数/MediaBox/旋转/加密/XMP）。

**Q10. 怎么把 PDF 渲染成图片？**
`pagella render in.pdf -o out/ --dpi 150`（`--page N` 单页；`--format raw|jpeg`）。

**Q11. 怎么对比两份渲染结果？**
`pagella diff a.png b.png --regions --heatmap --json`。

**Q12. 怎么处理加密 PDF？**
用 `--password <pw>`（用户自持口令）；`pagella reverse inspect` 查看加密与权限位。

**Q13. 怎么签章？**
`pagella sign in.pdf --cert cert --key key -o out.pdf`（RSA/ECDSA/SM2；`--gm` 国密；`--timestamp` 时间戳）。

**Q14. 怎么校验合规？**
`pagella validate in.pdf --profile pdfa|pdfua|pdfx|gongwen|signature|gm|ofd11 --json`。

**Q15. 有 OCR 吗？**
`pagella ocr scan.png -o out.md`（`--vertical` 竖排；`--json` 结构）。

**Q16. 怎么抽发票/证照字段？**
`pagella invoice extract invoice.xml --json`、`pagella license extract license.xml --json`。

**Q17. 怎么生成公文？**
`pagella typeset --template <id> input.md -o out.pdf`（GB/T 9704-2012，见 `docs/manual/04-gongwen.md`）。

**Q18. 能当服务用吗？**
`pagella serve --port 8710`（仅 127.0.0.1；`--token` 开启 Bearer 鉴权）。

**Q19. 有基准/判据吗？**
`pagella bench --suite smoke --json`、`pagella oracle run --suite cn --json`、`pagella interop --matrix`。

**Q20. 怎么跑全部自检？**
`make ci`（fmt/lint/test/bench/deny/check-wasm/cleanroom/goal-gate/verify-claims）。

## 开发与贡献

**Q21. 提交规范？**
Conventional Commits；PR 需 reviewer 批准 + `make ci` 全绿（见 `CONTRIBUTING.md`）。

**Q22. 怎么提安全漏洞？**
GitHub Security Advisories；72h 确认、30 天修复（见 `SECURITY.md`）。

**Q23. 有遥测吗？**
没有；无联网、无云依赖（见 `docs/telemetry.md` 与 `verify_claims.sh` 断言）。

**Q24. 会接受外部文档/标准作为判据吗？**
不会——判据全部自研（见 `docs/provenance.md`、`docs/oracle.md`）。

**Q25. 补丁/版本政策？**
Semver、LTS 24 个月、6 个月一个 minor（见 `docs/versioning.md`、`docs/lts.md`）。
