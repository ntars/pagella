# 国密与时间戳规范实现（自研）

本文件记录 `crates/pagella-gm` 与 `crates/pagella-tsa` 的自研来源与边界。实现全部为纯 Rust、无第三方密码库依赖；标准向量用于测试黄金值。

## SM3（GB/T 32905-2016）

- 实现：`crates/pagella-gm/src/sm3.rs`（流式 `Sm3::{new,update,finalize}` 与 `sm3()`）。
- 测试向量（本机 OpenSSL 4.1.1 核验）：
  - `SM3("") = 1ab21d8355cfa17f8e61194831e81a8f22bec8c728fefb747ed035eb5082aa2b`
  - `SM3("abc") = 66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0`
  - `SM3("abcd"×16) = debe9ff92275b8a138604889c18e5a4d6fdb70e5387e5765293dcba39c0c5732`

## SM4（GB/T 32907-2016）

- 实现：`crates/pagella-gm/src/sm4.rs`（ECB 单块、CBC + PKCS#7、CTR）。
- 测试向量：
  - `key = 0123456789abcdeffedcba9876543210`、单块加密 = `681edf34d206965e86b3e94f536e4246`
  - CBC(`hello world!`, IV `00..0f`) = `a64620bb8d94a98452b1e7ac547eb7e7`
  - CTR(`hello world!`, IV `00..0f`) = `6efdf00d52861fc258e193a3`

## SM2（GB/T 32918.1-4）

- 实现：`crates/pagella-gm/src/sm2.rs`
  - 256 位 Montgomery 模乘、模逆（费马）、Jacobian 点运算与标量乘；
  - `compute_za` / `message_digest`（SM3-ZA，默认 ID `1234567812345678`）；
  - `sign` / `sign_with_k` / `verify`；
  - `kdf` 与 `encrypt` / `decrypt`（`C1‖C3‖C2`，C3 完整性校验）。
- 标准向量：GM/T 0003.5 签名示例（私钥 `3945208F7B2144B13F36E38AC6D39F95889393692860B51A42FB81EF4DF7C5B8`，`message digest`，r/s 与公钥完全一致）。

## RFC 3161 时间戳结构

- 实现：`crates/pagella-tsa`（`TimeStampReq` / `TimeStampResp` / `TimeStampToken` / `TSTInfo` 的 DER 编解码）。
- 已与 `openssl ts -query` 输出互操作（TSQ 解析与重编码一致）。
- 边界：当前只做报文结构与解析，不含 TSA 签名证书链校验与本地 TSA 服务（后续 K-03 批次）。

## GM CMS 与 PDF 国密签名

- `pagella-gm::cms`：`build_detached_cms` / `verify_detached_cms`（SignedData + contentType/messageDigest 签名属性 + SM2-with-SM3 SignerInfo + SM3 摘要校验）；`self_signed_certificate`（SM2 公钥 X.509 + SM2 签名）；`issuer_and_serial` / `public_key_from_certificate`。
- `pagella-write::sign_pdf_gm`：PDF 增量更新 + 签名域 + ByteRange + GM CMS 写入 `/Contents`；`pagella validate --profile gm` 走 `verify_gm_signature_dictionary`。
- CLI：`pagella sign --gm`、`pagella validate --profile gm`、`pagella gm sm3|sm2-keygen|sm2-cert|sm2-sign|sm2-verify|tsa-parse`。

## OFD 签章生成与验签（`sign_ofd` / `verify_signatures`）

- `pagella_ofd::sign_ofd(bytes, cert_der, secret, sign_time)`：计算 SM3(Document.xml（已插入 Signature 引用）)，SM2 签名写入 `SignedValue.dat`，`Seal.esl` 写 base64 DER 证书，`Signature.xml` 写 SignedInfo（DigestMethod SM3、DigestValue、SignerID、SignTime、Reference FileRef="Document.xml"）。
- 验签：从 Signature.xml 读 SignedInfo/Seal/SignedValue；按 Reference 解析文件字节计算 SM3 与 DigestValue 比对（`DigestMismatch`）；用 Seal 中证书的 SM2 公钥验证签名（`SignatureMismatch`/`CertificateMismatch`）。
- CLI：`pagella ofd sign <in.ofd> -o <out.ofd> --secret <hex>`、`pagella ofd verify-sign <file.ofd>`。

## OFD 签章结构

- `pagella-ofd`：`OfdSignature` 读 `Signs/Sign_N/Signature.xml`、`Seal.esl`、`SignedValue.dat`；`OfdSignatureStatus`（Valid/DigestMismatch/SignatureMismatch/CertificateMismatch/InvalidSeal/MissingSignature）；`OfdPackage::verify_signatures()` 以 SM3 摘要 + SM2 验签；CLI `pagella ofd verify-sign <file.ofd>` 输出 `pagella.ofd-sign/v1`。

## 自研来源与边界

- 算法来自公开标准 GB/T 32905 / 32907 / 32918 与 RFC 3161；未拷贝任何第三方实现代码。
- 随机数来自 OS 熵源（`getrandom`，仅用于 SM2 随机数 k）。
- OFD 骑缝章 `pagella_ofd::sign_ofd_seam`（SM3 覆盖 Document.xml + 全部页面内容，`<ofd:Seam Pages=N>` 标记，`ofd sign --seam`）与 `verify_signatures` 校验（K-03/W-11）。
- 尚无 TSA 证书链/本地 TSA、`corpus/cn/gm` 自研样本与黄金报告（K-03 后续）。
