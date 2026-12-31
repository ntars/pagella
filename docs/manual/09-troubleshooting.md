# 09 排错与错误码

## 退出码

| 码 | 含义 | 典型场景 |
| --- | --- | --- |
| 0 | 成功 | — |
| 1 | 运行时错误（runtime） | 文件不存在、解析失败、口令错误、写文件失败 |
| 2 | 用法错误（usage） | 未知选项、缺少参数、非法值、不支持的扩展名 |
| 3 | 校验失败（validation） | `validate` 不通过 |

## 常见错误信息

| 信息 | 原因 | 处理 |
| --- | --- | --- |
| `unsupported convert input extension` | 输入扩展名不在支持列表 | `pagella convert --list` 查看支持格式 |
| `cannot read \`path\`` | 文件不存在/不可读 | 检查路径与权限 |
| `option \`--x\` requires a value` | 缺参数值 | 补上值 |
| `\`--page\` is 1-based` | 页码为 0 或负数 | 用 1 起始页码 |
| `invalid \`--dpi\` value` | 非数字或超出 1..=2400 | 使用合法范围 |
| `truncated DER` / `invalid DER` | 证书/签名数据损坏 | 重新导出证书 |
| 口令错误（decryption failed） | PDF 加密口令不对 | `--password` 传正确口令 |

## 自检

```sh
pagella --version
pagella validate file.pdf --profile basic --json
bash scripts/verify_claims.sh
bash scripts/pagella_goal_gate.sh
```

## 获取帮助

`pagella --help`、`pagella help <command>`；文档索引见 `docs/index.md`。

---

**English summary**: exit codes 0 success / 1 runtime / 2 usage / 3 validation; common error messages and remedies above.
