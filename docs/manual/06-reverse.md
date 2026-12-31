# 06 逆向与权限（reverse，合法边界）

## 合法边界

- 只做**结构解析**与**用户自持口令下的解密**；
- 不提供密码破解、许可绕过或批量盗版工具；
- 商标仅用于兼容性描述（见 `docs/reverse-formats.md`、`docs/naming.md`）。

## 用法

```sh
pagella reverse inspect file.pdf
pagella reverse inspect file.ofd
pagella text file.pdf --password '<user-password>'
pagella edit file.pdf --ops ops.json -o out.pdf --password '<user-password>'
```

`reverse inspect` 输出 `pagella.reverse/v1`（加密状态、算法、权限位、结构信息）。

## 支持的逆向范围

| 域 | 能力 |
| --- | --- |
| PDF | 加密/权限、畸形样本、对象流、xref 恢复 |
| 旧版 Office | OLE/CFB、BIFF8、Word97/PPT97 |
| 国产专有 | WPS/CEB/CEBX/SEP、UOF |
| CAJ/KDH | 容器解析 |
| OFD | 签章与验签 |
| 字体与图像 | 流解析、CFF 子集 |

## 注意

- 错口令 → 解密失败（退出码非 0，message 指明）；
- 不要用于破解他人文件；详见 `docs/telemetry.md`（无联网、无遥测）。

---

**English summary**: `reverse inspect` reports encryption/permissions/structure. Scope: structural analysis and decryption with the user's own password only (no password cracking).
