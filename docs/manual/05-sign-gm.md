# 05 签章与国密（sign / gm / ofd / tag）

## PDF PAdES 签名

```sh
pagella sign in.pdf --cert cert.pem --key key.pem -o signed.pdf
pagella sign in.pdf --cert cert.der --key key.der --digest sha512 --pss -o signed.pdf
pagella sign in.pdf --cert cert.pem --key key.pem --timestamp ts.der -o signed.pdf
pagella validate signed.pdf --profile signature --json
```

- 支持 RSA（PKCS#1 v1.5 / PSS）、ECDSA（`--ecdsa`）、国密 SM2/SM3（`--gm`）；
- 时间戳 `--timestamp` 写入 `/DSS /VRI`（RFC 3161）；
- `validate --profile signature` 输出 `pagella.validate/v1`。

## 国密工具（gm）

```sh
pagella gm sm3 file.bin                    # SM3 摘要
pagella gm sm2-keygen                      # 生成 SM2 密钥对 JSON
pagella gm sm2-sign <key> <file>
pagella gm sm2-verify <pubkey> <file> <sig>
pagella gm tsa-parse <resp.der>            # 解析 RFC 3161 TimeStampResp
```

## OFD 签章

```sh
pagella ofd sign in.ofd -o signed.ofd --secret <hex-key>
pagella ofd sign in.ofd -o sealed.ofd --secret <hex-key> --seam    # 骑缝章
pagella ofd verify-sign signed.ofd          # pagella.ofd-sign/v1 JSON
```

## PDF/UA 结构树

```sh
pagella tag in.pdf -o tagged.pdf --lang zh-CN
pagella validate tagged.pdf --profile pdfua --json
```

---

**English summary**: `sign` adds PAdES/国密 CMS / timestamp / DSS; `gm` exposes SM3/SM2/RFC3161 helpers; `ofd sign|verify-sign` signs OFD packages; `tag` adds a PDF/UA structure tree.
