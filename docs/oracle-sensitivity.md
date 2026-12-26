# Oracle 判据灵敏度门禁（M-02）

`scripts/oracle_sensitivity.py` 对 docx/xlsx/pptx 三类自研 golden 产物做最小变异，
断言 `pagella oracle diff` 每类变异均检出（非零指标）。

## 变体矩阵

| 格式 | 变异 | 检出指标 |
|------|------|----------|
| docx | line_text | line_text_mismatch_ratio |
| docx | line_y | line_y_max_delta |
| docx | page_count | page_count_delta |
| xlsx | cell_value | cell_value_mismatch_ratio |
| xlsx | cell_formula | formula_mismatch_ratio |
| xlsx | page_break | page_break_mismatch_ratio |
| xlsx | column_width | column_width_max_delta |
| pptx | bbox | bbox_max_delta |
| pptx | wrap | wrap_line_count_delta |
| pptx | shape_count | page_count_delta |

## 命令

```sh
python3 scripts/oracle_sensitivity.py          # 10 mutations, 0 failures
python3 scripts/oracle_sensitivity.py --selftest  # 确认变异器真的改动了产物
```

接入 `scripts/pagella_goal_gate.sh` U7。
