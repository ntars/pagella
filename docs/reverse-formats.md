# 逆向格式解析方法与边界

## 方法论

1. **侦察**：魔数/容器头、目录树、文本层/字体/图像，以合法自研样本 black-box 观察。
2. **自研解析**：按公开规范或观察到的结构自研解析器，不使用任何第三方 SDK/二进制。
3. **黄金值**：自研样本 + 自研真值表（`corpus/reverse/<format>/` + `corpus/golden-reverse/<format>/`）。
4. **红探针**：篡改 1 bit / 缺少字段必须 FAIL。

## 支持的逆向格式

- **PDF 加密**（X-01）：R2–R6（RC4/AES-128/AES-256）、权限位、Crypt filter。部分实现于 `crates/pagella-pdf/src/crypto.rs`。
- **二进制 Office**（X-02）：OLE/CFB、`.doc`/`.xls`/`.ppt`。待实现。
- **国产专有格式**（X-03）：`.wps/.et/.dps`、CEB/CEBX、SEP、UOF 2.0。待实现。
- **CAJ/KDH**（X-04）：知网容器、TOC、文本层、元数据。待实现。
- **OFD 签章**（X-05）：`Signs/Sign_N` 结构、Seal、SM2 验签。`crates/pagella-ofd` 已实现 parsing + `verify_signatures()`。
- **字体/图像/过滤器**（X-06）：CFF/CID/CMap、CCITT/JBIG2/JPX、LZW/ASCII85。部分已实现。

## 边界

- 不破解密码、不绕过 DRM/访问控制。
- 不使用任何外部二进制（mutool/qpdf/veraPDF/PDFKit）。
- 不打包厂商 SDK。
- 商标描述性使用声明（K-08）。
