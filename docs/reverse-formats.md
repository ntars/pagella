# 逆向格式解析方法与边界

## 方法论

1. **侦察**：魔数/容器头、目录树、文本层/字体/图像，以合法自研样本 black-box 观察。
2. **自研解析**：按公开规范或观察到的结构自研解析器，不使用任何第三方 SDK/二进制。
3. **黄金值**：自研样本 + 自研真值表（`corpus/reverse/<format>/` + `corpus/golden-reverse/<format>/`）。
4. **红探针**：篡改 1 bit / 缺少字段必须 FAIL。

## 支持的逆向格式

- **PDF 加密**（X-01）：R2–R6（RC4/AES-128/AES-256）、权限位、Crypt filter 于 `crates/pagella-pdf/src/crypto.rs`；`corpus/reverse/pdf/` 30 份自研加密样本（R2–R6 × 口令/权限组合）与 `golden.json`，`scripts/verify_reverse_pdf_crypto.py` 30/30；错误口令返回 `pagella.crypto: bad password`；`edit` 打开加密 PDF 后可**编辑并增量重加密**（`Document::reencrypt_object` + `incremental_save` 保留 `/Encrypt`）。
- **二进制 Office**（X-02）：OLE/CFB 容器（`pagella-cfb`）、`.doc` Word97 FIB/CLX（`pagella-doc`）、`.xls` BIFF8（`pagella-xls`）、`.ppt` PowerPoint97 记录树（`pagella-ppt`）；`corpus/reverse/office/` 30 份自研样本（10 xls + 10 doc + 10 ppt）与 `golden.json`，`scripts/verify_reverse_office.py` 30/30 通过；`pagella reverse inspect` 输出 CFB 流列表。
- **国产专有格式**（X-03）：UOF 2.0（`content.xml`）；`.wps/.et/.dps`（ZIP/XML 与 CFB `WpsText` 流）；CEB/CEBX（自研 `CEB1`/`CEBX` 头 + zlib 文本）；SEP（自研 `SEP1` 头 + zlib 文本）；`corpus/reverse/cn-proprietary/` 40 份样本（10 UOF + 10 WPS + 10 CEB/CEBX + 10 SEP）+ `golden.json`，`scripts/verify_cn_proprietary.py` 40/40。
- **CAJ/KDH**（X-04）：自研 CAJ1 容器（`pagella-caj`）：页表 TOC、文本层、元数据（`metadata_json`）；`pagella reverse inspect <file.caj|.kdh>` 输出 `pagella.reverse/v1`（pages/metadata/text_length）；`corpus/cn/caj/` 20 份合成样本 + golden，`scripts/verify_cn_caj.py` 20/20。
- **OFD 签章**（X-05）：`Signs/Sign_N` 结构、Seal、SM2 验签。`crates/pagella-ofd` 已实现 parsing + `verify_signatures()`。
- **字体/图像/过滤器**（X-06）：CFF/CID/CMap、CCITT/JBIG2/JPX、LZW/ASCII85。部分已实现。

## 边界

- 不破解密码、不绕过 DRM/访问控制。
- 不使用任何外部 PDF 工具二进制。
- 不打包厂商 SDK。
- 商标描述性使用声明（K-08）。
