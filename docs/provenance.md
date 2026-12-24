# 出处与资产登记（Provenance）

本文档登记 Pagella 全项目的代码、算法、语料、字体、标准引用与格式逆向观察的来源。所有资产均为自研，无第三方 GPL/AGPL 源码或二进制。

## 代码与算法

| 模块 | 来源 | 许可 |
|------|------|------|
| `crates/pagella-ir` | 自研 | MIT |
| `crates/pagella-pdf` | 自研（PDF 规范自研实现） | MIT |
| `crates/pagella-write` | 自研 | MIT |
| `crates/pagella-render` | 自研 | MIT |
| `crates/pagella-typeset` | 自研（clreq/GB/T 9704 规则自研） | MIT |
| `crates/pagella-docx` | 自研（ECMA-376 自研解析） | MIT |
| `crates/pagella-epub` | 自研 | MIT |
| `crates/pagella-ofd` | 自研（OFD 1.1 自研解析） | MIT |
| `crates/pagella-pptx` | 自研 | MIT |
| `crates/pagella-xlsx` | 自研 | MIT |
| `crates/pagella-understand` | 自研 | MIT |
| `crates/pagella-bench` | 自研 | MIT |
| `crates/pagella-cli` | 自研 | MIT |
| `crates/pagella-gm` | 自研（SM2/SM3/SM4 按公开标准自研） | MIT |
| `crates/pagella-tsa` | 自研（RFC 3161 自研解析） | MIT |
| `crates/oracle` | 自研（report@1 / diff@1 协议） | MIT |

## 语料与字体

| 资产 | 来源 | 许可 |
|------|------|------|
| `corpus/selfhosted/`（6660 份） | 自研生成器 `scripts/gen_selfhosted_corpus.py` | MIT |
| `corpus/oracle/<sha>.json`（6660 份） | 自研真值表 | MIT |
| `assets/fonts/PagellaSelfhosted.ttf` | 自研笔画字体 `scripts/gen_selfhosted_font.py` | MIT |
| `corpus/files/pdfjs/` | pdf.js 测试样本（Apache-2.0，仅开发冒烟） | Apache-2.0 |
| `corpus/files/poi-docx/` | POI 测试样本（Apache-2.0，仅开发冒烟） | Apache-2.0 |
| `corpus/files/ofdrw-ofd/` | OFDReaderWriter 测试样本（Apache-2.0，仅开发冒烟） | Apache-2.0 |

## 标准引用

仅引用标准编号，不贴标准正文：
- GB/T 9704-2012 公文格式
- GB/T 15834 标点符号用法
- GB/T 32905-2016 SM3 密码杂凑算法
- GB/T 32907-2016 SM4 分组密码算法
- GB/T 32918.1-4 SM2 椭圆曲线公钥密码算法
- GB/T 33190-2016 UOF 2.0
- GB 18030-2022 中文编码字符集
- OFD 1.1 (GB/T 33190)
- RFC 3161 Time-Stamp Protocol
- RFC 5652 Cryptographic Message Syntax
- ECMA-376 Office Open XML
- W3C CLReq (Chinese Layout Requirements)

## 格式逆向观察

逆向解析方法与边界见 `docs/reverse-formats.md`。本项目不使用任何第三方二进制或 SDK。

## 自研来源与边界

- 所有算法实现来自公开规范自研，未拷贝任何第三方代码。
- 第三方语料（pdfjs/poi/ofdrw）仅作开发冒烟，不作验收判据。
