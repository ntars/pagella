# RFC NNNN: <标题>

- 状态：draft（`draft` / `accepted` / `rejected` / `withdrawn`）
- 日期：YYYY-MM-DD
- 作者：@handle
- 关联：ADR / issue / 之前的 RFC

## 问题

要解决什么问题？现状是什么？为什么现在要做？

## 方案

具体做法、接口（CLI / `doc-ir` / `report@1` / HTTP API）、受影响 crate 与文件。

## 兼容性

- `doc-ir` v1 / `pagella-oracle/report@1` / HTTP API / CLI 退出码是否受影响？
- 需要版本号怎么变（major / minor / patch）？是否需要迁移步骤？

## 取舍与替代方案

有哪些替代做法？为什么不选？

## 回滚

如果方案失败，怎么回滚？是否有数据/格式迁移不可逆？

## 验收

可执行的验收命令（`make ci`、`pagella_goal_gate.sh`、`verify_claims.sh` 或新增断言）。
