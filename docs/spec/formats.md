# 格式能力矩阵（Format Capability Matrix）

Pagella 各格式读/写/渲染/结构提取/逆向能力矩阵。`pagella convert` 的实际支持以本表为准。

| 格式 | 读 | 写 | 渲染 | 结构提取 | 逆向 | crate |
|------|----|----|------|----------|------|-------|
| DOCX | ✅ | ✅ | — | ✅ | — | pagella-docx |
| XLSX | ✅ | ✅（值/文本/公式/数字格式/视觉样式/条件格式/数据验证/合并/列宽/冻结窗格/行高/行断点/图片 drawing；图表转占位文本并记 loss，透视表/VBA 记 loss） | — | ✅ | — | pagella-xlsx |
| PPTX | ✅ | ✅ | — | ✅ | — | pagella-pptx |
| PDF | ✅ | ✅ | ✅ | ✅ | ✅（加密 R2–R6 部分） | pagella-pdf |
| OFD | ✅ | ✅（最小 OFD 1.1 包） | — | ✅ | ✅（签章结构） | pagella-ofd |
| EPUB | ✅ | ✅ | — | ✅ | — | pagella-epub |
| CAJ / KDH | ✅（自研 CAJ1 容器；真实厂商格式未验证） | — | — | ✅ | ✅（CAJ1 结构） | pagella-caj |
| XLS | ✅ | — | — | ✅ | — | pagella-xls |
| DOC | ✅ | — | — | ✅ | — | pagella-doc |
| PPT | ✅ | — | — | ✅ | — | pagella-ppt |
| UOF | ✅（UOF 2.0 content.xml） | ✅（最小 UOF 包） | — | ✅ | — | pagella-wps |
| WPS/ET/DPS | ✅（ZIP/XML 与 CFB WpsText 样本） | ✅（UOF 映射最小包） | — | ✅ | — | pagella-wps |
| CEB / CEBX / SEP | ✅（自研 CEB1/CEBX/SEP1 容器；真实厂商格式未验证） | — | — | ✅ | — | pagella-wps |
| TXT / GB18030 / GBK | ✅（纯文本输入） | — | — | — | — | pagella-encoding |
| MD | —（仅 `typeset` 输入，不是 `convert`） | — | — | — | — | pagella-typeset |
| HTML | — | — | — | — | — | planned |
| JSON | ✅（OCR JSON 输入） | — | — | ✅ | — | pagella-ir |

## 自研来源与边界

- 所有格式读入器/写出器全部自研（MIT、纯 Rust），无外部运行时依赖。
- CAJ 写出、厂商 CAJ/CEB/CEBX/SEP 全量解析（当前支持自研 CAJ1/CEB1/CEBX/SEP1 与 UOF/WPS 最小包）与 CFF 大字符集子集化为后续交付物；`convert --list` 与上表一致。

## XLSX 公式支持（MB-02 / 第 49 轮，第 61 轮、第 64 轮、第 66 轮、第 69 轮扩展）

`crates/pagella-xlsx/src/formula.rs` 支持（数值/文本/布尔与错误值结果）：

- 字面量与引用：数字（含科学计数法 `1E3`、`1.5E-2`）、字符串字面量（`"a""b"` 转义）、布尔 `TRUE`/`FALSE`、数组常量 `{1,2,3}`/`{1,2;3,4}`（逗号分列、分号分行）、单元格与区域引用 `A1`、`A1:B3`、绝对/混合引用 `$A$1`、`A$1`、`$A1`；跨表引用 `Sheet2!A1`、`'Sheet name'!A1` 及跨表区域 `Sheet2!A1:A3`（多 sheet 工作簿按 sheet 名建立原始值/公式表，跨表递归求值并检测跨表循环引用；缺失工作表返回 `#REF!`）；3D 多表区域 `Sheet1:Sheet3!A1`、`Sheet1:Sheet3!A1:B1` 与 `'Sheet1:Sheet3'!A1` 按工作簿 sheet 顺序展开（标量 3D 引用返回 `#VALUE!`）；外部工作簿引用 `[Book1.xlsx]Sheet1!A1` 与区域 `[Book1.xlsx]Sheet1!A1:A3` 优先使用 `xl/externalLinks/*` 缓存值（逐公式记 `xlsx_external_reference_cached` loss），缓存缺失时求值为 `#REF!` 并逐公式记 `xlsx_external_reference_omitted` loss；`xl/externalLinks/*` 与 rels 原文写入 `xlsx-external-links` Annotation，XLSX 写回恢复 `externalReferences`/`externalLinks` 部件；结构化引用 `Table1[Column]`、`Table1[[#Data],[Column]]`、`Table1[#All]`/`[#Data]`/`[#Headers]` 按 `xl/tables/*.xml` 的 `ref` 与列名展开为单元格区域；整列/整行引用 `A:A`、`A:B`、`1:1`、`1:3` 以已用单元格范围展开（空单元格按空白补入）；
- 运算：`+ - * / ^`、比较 `= <> < > <= >=`、文本连接 `&`、一元 `+/-`、括号；`1/0` 等除零返回 `#DIV/0!`；
- 函数（82 个）：`SUM`、`AVERAGE`、`COUNT`、`MAX`、`MIN`、`ROUND`、`IF`、`IFS`、`IFERROR`、`ABS`、`INT`、`MOD`、
  `ROUNDUP`、`ROUNDDOWN`、`TRUNC`、`SIGN`、`SQRT`、`POWER`、`EXP`、`LN`、`LOG10`、`PI`、
  `SIN`、`COS`、`TAN`、`DEGREES`、`RADIANS`、`AND`、`OR`、`NOT`、`MEDIAN`、`PRODUCT`、
  `FLOOR`、`CEILING`、`COUNTIF`、`COUNTIFS`、`SUMIF`、`SUMIFS`、`AVERAGEIF`、`AVERAGEIFS`、
  `LARGE`、`SMALL`、`INDEX`、`MATCH`、`VLOOKUP`、`XLOOKUP`、`SUMPRODUCT`、`LEFT`、`RIGHT`、`MID`、`LEN`、
  `DATE`、`YEAR`、`MONTH`、`DAY`、`TEXT`、`COUNTBLANK`、`COUNTA`、`TRIM`、`UPPER`、`LOWER`、`CONCAT`、`TEXTJOIN`、`SUBSTITUTE`、`FIND`、`SEARCH`、`EXACT`、`REPT`、`TEXTBEFORE`、`TEXTAFTER`、`VALUE`、`NUMBERVALUE`、`TIME`、`HOUR`、`MINUTE`、`SECOND`、`TODAY`、`NOW`、`SEQUENCE`、`FILTER`、`SORT`、`UNIQUE`；
- `SUM`/`AVERAGE`/`COUNT`/`MEDIAN`/`PRODUCT` 同时统计区域与标量参数（如 `=SUM(A1:A3,10)`）；
- 条件函数支持数值与文本条件及比较符：`COUNTIF(A1:A5,">2")`、`COUNTIF(B1:B3,"apple")`、
  `SUMIF(A1:A5,">3",C1:C5)`、`SUMIFS(C1:C5,A1:A5,">1",A1:A5,"<5")`、`COUNTIFS`、`AVERAGEIFS`；文本条件支持通配符 `*`/`?`（大小写不敏感）与 `~` 转义（如 `COUNTIF(A1:A3,"ap*")`、`"<>ap*"`）；
- 查找函数：`VLOOKUP(lookup, table, col, FALSE/TRUE)`（精确/升序近似）、`INDEX`、`MATCH(lookup, array, 0|1|-1)`、`XLOOKUP(lookup, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])`（精确/下一个更小/更大与正反向搜索）；`SUMPRODUCT` 按元素相乘求和（文本按 0 处理）；`IFS` 返回首个真条件对应值（无匹配为 `#N/A`）；
- 文本/统计函数：`TEXT(value, format)` 支持数字格式（`#,##0.00`、`0.00%` 等，复用 reader 的数字格式实现）、日期/时间格式（`yyyy-mm-dd`、`yyyy/m/d`、`hh:mm`、`hh:mm:ss`、`AM/PM` 与 `A/P` 12 小时制，`m` 按相邻 `h`/`s` 区分月/分钟）、科学计数格式（`0.00E+00`）、文本格式 `@`、分号分段与 `[>100]`/`[<=...]` 条件段、尾随逗号千分位缩放（`#,##0,"K"`）与带引号字面量；`[Red]`/`[ColorN]` 颜色 token 被剥离并记 `xlsx_text_format_color_omitted` loss；`COUNTBLANK` 统计空白/空文本单元格，`COUNTA` 统计非空单元格；`TRIM`（去首尾空白并折叠内部空格）、`UPPER`/`LOWER`、`CONCAT`、`TEXTJOIN(delimiter, ignore_empty, ...)`、`SUBSTITUTE(text, old, new, [instance])`、`EXACT`、`REPT`、`TEXTBEFORE`/`TEXTAFTER`（`instance_num`、`match_mode`、`if_not_found`）、`VALUE`、`NUMBERVALUE`、`FIND`（区分大小写）与 `SEARCH`（不区分大小写）均支持 `*`/`?` 通配符与 `~` 转义；
- 日期时间函数：`DATE(year, month, day)`、`YEAR`、`MONTH`、`DAY`、`TIME(hour, minute, second)`、`HOUR`、`MINUTE`、`SECOND`、`TODAY`、`NOW`（`TIME` 按 24 小时取模；`TODAY`/`NOW` 取当前 UTC 时间序列号，`NOW` 含小数日）；`DATE` 默认使用 Excel 1900 日期系统（序列号 1 = 1900-01-01，1900-02-29 保留兼容；`DATE` 支持月份/日期溢出归一化，如 `DATE(2026,13,1)` = 2027-01-01）；读取 `<workbookPr date1904="1">` 后切换为 1904 日期系统（`DATE(1904,1,1)` = 0，`DATE(2026,12,31)` = 44925，`YEAR`/`MONTH`/`DAY`/`TEXT` 同步）；
- 错误语义：`#DIV/0!`、`#VALUE!`、`#REF!`、`#NAME?`、`#NUM!`、`#N/A` 在运算中显式传播并写入结果单元格，`IFERROR` 可捕获；`evaluate_value()` 返回 `Value`，旧的 `evaluate()` 数值 API 保持兼容（错误映射为 `Err`）；
- 读取器展开共享公式（`<f t="shared" si="..">` 主单元格 + 依赖格相对引用按行/列偏移重写，`$` 绝对引用不偏移）；数组公式 `<f t="array" ref="..">` 记录 `xlsx_array_formula_approximated` loss，多格 ref 对顶层数组常量/区域/动态数组结果按 `ref` 区域溢出写入；普通公式返回多值（`SEQUENCE`/`FILTER`/`SORT`/`UNIQUE`）时按 `rows × cols` 动态溢出，记录 `xlsx_dynamic_array_spilled` loss 并把范围写入 `xlsx-meta` 的 `array` 字段（写回恢复 `<f t="array" ref="..">`）；目标区域与已占用单元格/公式/合并区域/已有溢出/工作表边界冲突时求值为 `#SPILL!` 并记录 `xlsx_spill_conflict` loss；`SEQUENCE(rows,[cols],[start],[step])`、`FILTER(array,include,[if_empty])`、`SORT(array,[sort_index],[sort_order],[by_col])`、`UNIQUE(array,[by_col],[exactly_once])` 支持数组常量、区域与元素级比较/算术表达式；公式引用使用未格式化的数值（千分位/百分比等显示格式不影响计算）；多 sheet 工作簿按 `xl/_rels/workbook.xml.rels` 解析 sheet 部件路径（缺 rels 时回退 `sheetN.xml` 位置命名）；sheet XML 采用行级片段解析（主解析与跨表预扫描均逐 `<row>` 解析，不构建整张 sheet 的 XML DOM），`xl/externalLinks/*` 原文与 rels 保存到 `xlsx-external-links` Annotation 供写回；单 sheet 不做额外预扫描。
- 边界：动态数组仅支持 `SEQUENCE`/`FILTER`/`SORT`/`UNIQUE` 及其顶层嵌套，尚不支持 `SORTBY`/`TAKE`/`DROP`/`VSTACK`/`HSTACK`/`MAKEARRAY`/`LAMBDA` 等函数，数组函数出现在标量函数参数内（如 `SUM(SEQUENCE(3))`）尚不展开；外部工作簿只使用 `xl/externalLinks/*` 缓存值，不读取外部文件本体，缓存缺失返回 `#REF!`；结构化引用仅支持 `Table[Column]`/`[#All]`/`[#Data]`/`[#Headers]`/`[[#Data],[Column]]`，不支持 `[#This Row]`/`[@Column]` 与跨表预扫描中的表格展开；`TEXT` 的 `[Red]` 仅剥离并记 loss（不渲染颜色），条件段仅支持简单数值比较，不支持本地化月名/货币符号/分数格式/经过时间 `[h]:mm`；`TODAY`/`NOW` 使用 UTC 而非本地时区；不支持的公式保留缓存值，无缓存时写 `#VALUE!`（循环引用写 `#REF!`，缺失工作表写 `#REF!`）。

## 能力边界与降级声明（MB-02）

| 能力 | 状态 | 说明 / 命令 |
|---|---|---|
| XLSX 公式 | 支持（82 函数，数值/文本/布尔与错误值结果） | 见上节；支持绝对引用、文本/通配符条件、共享公式、跨表引用/区域（含跨表循环检测）、3D 多表区域、数组常量、动态数组（`SEQUENCE`/`FILTER`/`SORT`/`UNIQUE`）与 `#SPILL!` 冲突检测、整列/整行与结构化表引用、`TEXT`（含时间/AM-PM/条件段/缩放/颜色 loss）、`EXACT`/`REPT`/`TEXTBEFORE`/`TEXTAFTER`/`VALUE`/`NUMBERVALUE`/`TIME`/`HOUR`/`MINUTE`/`SECOND`/`TODAY`/`NOW`、1904 日期系统、外部链接缓存值与部件往返、逐公式外部引用 loss、行级 sheet XML 片段解析、查找/日期函数与错误语义；外部文件本体不解析，缓存缺失时返回 `#REF!` 并记 loss |
| XLSX 图表 / 数据透视 / 条件格式 / 超链接 | **图表按系列缓存生成带标题/坐标轴/网格/图例/数据标签的 PNG 图像 + 文本摘要（含系列名/类别/数值）；支持 series 颜色、stacked/percentStacked、area/radar/doughnut；透视表/VBA 记 loss；图表工作表转图像+文本页；条件格式 cellIs dxf、colorScale、dataBar（近似填充）、containsText 等应用到 PDF/PPTX 并随 XLSX 写回保留；外部超链接生成 PDF `/Subtype /Link` 注释** | 图表 anchor 与 chartsheet 读取 `xl/charts/chart*.xml` 标题/类型/分组/系列数，并解析 `c:ser` 的系列名、`c:spPr` solidFill 颜色、`c:cat` 类别与 `c:val`/`c:yVal` 数值缓存，产出 `Chart: <title> (<type>, N series); Categories: ...; Series: <name>: v1, v2` `Text` 摘要块；有数值系列时用纯 Rust PNG 编码器生成图表图像（`Image` block + `chart:<chart path>` 资源 + `xlsx_chart_placeholder` loss）：bar/line/scatter/pie/doughnut/area/radar、stacked/percentStacked、系列颜色、ASCII 标题/类别/数值标签/图例（非 ASCII 用索引/S1 回退）、坐标轴与网格线，PDF 写入 `/Subtype /Image` XObject、PPTX 写入 `<p:pic>`（仍非 chart graphicFrame）；无缓存数值时保留文本占位；`xl/chartsheets/*.xml` 经 chartsheet/drawing rels 解析 chart 后生成 `Sheet: <name>` + 图表图像/文本页；`xl/pivotTables/*.xml` 记 `xlsx_pivot_omitted`，`xl/vbaProject.bin` 记 `xlsx_vba_omitted`；条件格式/数据验证保留在 `xlsx-meta` 并随 XLSX 写回，`cellIs` 规则按 dxf 填充/字体颜色/加粗、`colorScale` 按最小/最大/数值/百分比阈值插值填充、`dataBar` 近似为实心填充（记 `xlsx_conditional_format_approximated`）、`containsText`/`notContainsText`/`beginsWith`/`endsWith` 按 dxf 应用，`iconSet` 等记 `xlsx_conditional_format_omitted`；外部超链接经 sheet rels 解析为单元格样式 `link`，PDF 生成 `/Subtype /Link` 注释与 `/URI`，无外部目标/内部链接仍记 `xlsx_hyperlink_omitted` |
| PDF 缺字字形 | **降级**（占位字形 + 正确 ToUnicode） | 默认自研字体缺字渲染为占位方框，文本层保留原 Unicode；`convert --font <ttf\|otf>` 可嵌入调用方 CJK 字体（见 `docs/fonts.md`） |
| XLSX 宏 / VBA | **不支持**（记录 loss） | `xl/vbaProject.bin` 被忽略并记录 `xlsx_vba_omitted`（path 指向该部件） |
| PDF AcroForm | 支持 | `pagella forms list <pdf> [--json]` / `pagella forms fill <pdf> --set name=value -o out.pdf`；`edit --ops '{"form":{...}}'`；字段 Tx/Btn/Ch（含多选、富文本、旋转外观） |
| PDF 附件（EmbeddedFiles） | 支持 | `edit --ops` 的 `attach` / `detach`；API `pagella_write::attachments::{list_attachments,add_attachment,remove_attachment}` |
| DOCX 内嵌对象 / OLE / 附件 | **不支持**（降级：忽略） | `w:object` / `oleObject` 被忽略；不提取 attachment |
| DOCX / PPTX / XLSX 表格写回 | 支持（单元格文本/合并/列宽） | 统一 per-cell `row_spans`（`0`=合并续格，`>1`=纵向跨度，同行连续 `0`=横向跨度，见 `pagella_ir::decode_table_merges`）：消费 Table block 后紧随的 `Text` 块（xlsx 风格行文本按 `\t` 拆列；docx/epub 风格单元格文本按行主序填充并跳过续格）；docx 写出 `<w:gridSpan>` 与 `<w:vMerge>`，pptx 写出 `<a:tc gridSpan/rowSpan/hMerge/vMerge>`，xlsx 写出 `<mergeCell>` 与列宽 |
| XLSX 写回 | 支持（值/文本/合并/列宽/公式/数字格式/视觉样式/条件格式/数据验证/冻结窗格/行高/行断点/图片 drawing；图表记 loss） | `ir_to_xlsx`/`ir_to_xlsx_with_images` 从 XLSX 风格 IR（`Sheet: 名称` 标题 + Table + tab 行文本 + 可选 `xlsx-meta:<sheet>` Annotation JSON + `xlsx-styles` 原始 styles.xml + Image blocks/媒体）重建 `[Content_Types].xml`/`_rels/.rels`/`xl/workbook.xml`/`xl/_rels/workbook.xml.rels`/`xl/styles.xml`/`xl/worksheets/sheetN.xml`/`xl/worksheets/_rels/*`/`xl/drawings/*`/`xl/media/*`；原样回写 `xl/styles.xml`（字体加粗/字号/颜色、填充、边框、对齐、dxfs 等）与单元格 `style_id`/`s=`，单元格写出 `<f>`+缓存 `<v>`、`<pane>`、`ht`、`<autoFilter>`/`<conditionalFormatting>`/`<dataValidations>`/`<rowBreaks>`、`<drawing>` 与 oneCellAnchor 图片；`convert -o .xlsx`（传入 `xlsx_to_ir_with_images` 的媒体）与 `write_ir(Format::Xlsx)` 可用；不写图表/透视/VBA/超链接部件（reader 记录 `xlsx_chart_placeholder`/`xlsx_chart_omitted`/`xlsx_pivot_omitted`/`xlsx_vba_omitted`/`xlsx_drawing_omitted`/`xlsx_image_omitted`/`xlsx_style_omitted`/`xlsx_rich_text_omitted`/`xlsx_number_format_color_omitted`/`xlsx_hyperlink_omitted`/`xlsx_conditional_format_approximated` loss） |
| XLSX 视觉样式跨格式渲染（PDF/PPTX） | 支持（字体加粗/斜体/颜色/字号、实心/渐变/图案近似填充、逐边边框、水平/垂直对齐、主题色与 tint、合并单元格网格、富文本 run 装饰、行高、条件格式 dxf/colorScale/dataBar、PDF 超链接注释） | reader 解析 `xl/styles.xml` + `xl/theme/theme1.xml`（clrScheme 主题色，`theme` 索引 0=lt1/1=dk1/2=lt2/3=dk2/4..9=accent1..6/10=hlink/11=folHlink，支持 `tint`），把每格解析后的视觉样式写入 `Annotation { alt: "xlsx-cell-styles:<sheet>", block: Some(table_block_index), contents: {"rows":[...],"row_heights":{...}} }`（JSON，仅含非默认属性，含 `border_sides`/`vertical`/`link` 与 `ht` 行高）；渐变/图案填充分别按平均色/fgColor 近似为实心填充并保留 `gradient_fill`/`pattern_fill` loss；富文本 run 写入 `Annotation { alt: "xlsx-rich-text:<sheet>", block: Some(table_block_index), contents: {"rows":[{"<col>":[{"text":...,"bold":...,"italic":...,"color":...,"font_size":...,"underline":...,"strike":...,"vert_align":...,"font_family":...,"highlight":...,"shading":...}]}]} }`；PDF writer 对带标记的 Table block 按列宽/行高渲染网格（填充矩形、逐边细矩形边框、单元格文字颜色/字号/水平与垂直对齐、加粗用 `2 Tr`、斜体用文本矩阵斜切、富文本按 run 分段定位并绘制下划线/删除线/上标下标/高亮底色），消费 `row_spans` 跳过合并续格并按合并跨度绘制一次填充/边框矩形（合并高度按页面可用高度截断），列宽按 print area 的 `col_start` 对齐；PPTX writer 在表格 `<a:tc>` 写入 `<a:tcPr>` 填充/逐边线、`<a:tr h>` 行高、`<a:bodyPr anchor>` 垂直对齐、run 级 `<a:rPr b/i/sz/u/strike/baseline>`/`<a:solidFill>`/`<a:highlight>`/`<a:latin>`/`<a:t>` 与 `pPr algn`；`wrapText`/非默认单元格字体族/对角线边框/`dxfs`/渐变/图案等未精确渲染细节以 `xlsx_style_omitted` 消息（`wrap_text`/`font_family`/`diagonal_border`/`dxf`/`gradient_fill`/`pattern_fill`）记录；数字格式颜色记 `xlsx_number_format_color_omitted`；不支持的富文本 run 属性（字体族在 PDF）记 `xlsx_rich_text_omitted`；外部超链接在 PDF 生成 `/Subtype /Link` 注释；XLSX 写回保留富文本 `<is><r><rPr>...`（含 `u`/`strike`/`rFonts`/`vertAlign`/`highlight`/`shd`） |
| DOCX/PPTX 辅助内容、引用/多节、图片与形状回读 | 支持（helper 结构回写/脚注批注锚点/多节页眉类型/页面属性/简单与 SEQ/DATE/IF 域/连续分节/不等宽分栏/文本框按节/非 PDF running 页眉页脚/图片/bbox；高级样式与复杂域结构不写） | `docx_to_ir` 把 helper 段落追加为 IR `Text` 块并用 `Annotation`（`alt="docx-aux:<part>"` + `block`）标记来源，辅助文本支持 `{{PAGE}}`/`{{NUMPAGES}}` 域占位；正文 `{{FN:id}}`/`{{EN:id}}`/`{{CM:id}}` 占位映射脚注/尾注/批注引用，`{{FLD:kind|instr|display}}` 映射简单/复杂 TOC/REF/HYPERLINK 域与 `w:hyperlink`；按节 `w:sectPr` 的 `pgSz` 切分为多个 IR Page（支持横竖版），每页尺寸取 `pgSz`/20，`docx-sections` 保存 `pg_sz`/`pg_mar`/`cols` 供 writer 回写与 PDF layout 使用版心边距；`docx-aux-info:<part>` 保存 id/author/date/initials，`docx-sections` 保存多节 `break_after_block`、`[w:type, part]` header/footer references 及 `pg_sz`/`pg_mar`/`cols` 属性；`ir_to_docx_with_images` 把带标记块回写 `word/header*.xml`/`footer*.xml`/`footnotes.xml`/`endnotes.xml`/`comments.xml` 及 rels、段落级/最终 `sectPr` 引用与页面属性且正文不重复，并嵌入 media（`word/media/*`+`w:drawing`）；PDF/PPTX/EPUB/OFD writer 通过 `pagella_ir::render_text_placeholders` 剥离 FN/EN/CM 标记并把 FLD 还原为显示文本，`render_text_placeholders_for_page` 在 PPTX/EPUB/OFD 按当前页/总页数展开 `{{PAGE}}`/`{{NUMPAGES}}`；PDF writer 按 `docx-sections` 的 `pg_mar` 应用每页边距与页眉页脚距离、消费 `cols` 的 `num`/`space` 实现等宽分栏（1–4 栏）、按节 `w:type`（default/first/even）在每页顶部/底部渲染 running 页眉页脚（跳过正文流中的 header/footer 辅助块），把正文引用的脚注/尾注/批注文本放到引用所在页底部（`docx-aux-info` 的 id 与 `docx-aux` 文本配对），分页后把 `{{PAGE}}`/`{{NUMPAGES}}` 替换为当前页码/总页数；docx reader 把表格/图片按 body 顺序（含嵌套表格与段落内 drawing）归入所在节页，并识别 SEQ/DATE/IF 简单域与复杂域为 `{{FLD:...}}`；`ir_to_pptx_with_images` 嵌入 `ppt/media/*`+slide rels+`p:pic`；缺失资源记录 `image_missing` `LossRecord` 并由 CLI 打印 warning；`pptx_to_ir` 读取 `p:sp`/`p:pic` 的 `a:xfrm` bbox（往返误差 ≤1pt）、`a:tbl` 表格块与 `p:pic` 图片（Image block + resources `ppt/media/*`）；第 67 轮：`docx-sections` 增加 `type`（`nextPage`/`continuous`/`evenPage`/`oddPage`）、`title_pg`、`even_and_odd_headers`（读取 `word/settings.xml`）与 `col_items`（`<w:col>` 不等宽/间距）；PDF writer 对 `continuous` 接续同页、对 `evenPage`/`oddPage` 补空白页、按 `col_items` 不等宽分栏、短节末页两栏均衡、`w:sep` 画分隔线、无 header/footer 引用的节继承上一节，文本框在正文段落/表格处按节归位；PPTX/EPUB/OFD 通过 `docx_running_aux` 跳过正文流中的 header/footer 辅助块并在每页/幻灯片/章节顶部/底部渲染 running 页眉页脚（占位符按当前页/总页数展开）；SEQ 按标识符自动编号（支持 ARABIC/ROMAN/ALPHABET）、IF 条件重算显示文本，DATE 保留缓存显示并记录 `docx_field_cached` loss |
| OFD 版本 | OFD 1.1（最小包读写） | 仅解析 1.1 结构；其它版本字段忽略 |
| EPUB | 基础（章节/文本/图片/表格） | 不做完整 CSS 布局（见下节） |

写入路径：表单/附件写入只写调用方指定的输出路径（不落 `/tmp` 之外的隐藏目录）；`forms fill` 与 `edit` 均只读输入、写 `-o` 目标。

## EPUB 渲染范围（W-14）

EPUB 仅转换为 IR / PDF 基础文本（章节按 spine 顺序），不做阅读器级 CSS 布局；
自研 EPUB 语料见 `corpus/selfhosted-epub/`（20 份，`scripts/verify_selfhosted_epub.py` 校验章节顺序）。
