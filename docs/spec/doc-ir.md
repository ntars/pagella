# `doc-ir` v1 统一文档内核规范

`doc-ir` 是 Pagella 所有读入器/写出器共用的统一语义与几何模型，目标是统一市面 Office 几件套各自错乱的核心：无论输入是 DOCX / XLSX / PPTX / PDF / OFD / EPUB / CAJ / WPS，都映射到同一 IR，再由统一写出器产出任何支持的目标格式。

## 版本与结构

- `IR_SCHEMA_VERSION = 1`（`crates/pagella-ir/src/lib.rs`）。
- `Document`：`pages`、`resources`、`annotations`、`source_format`、`losses`。
- `Page`：`width`/`height`（pt，左上原点）、`blocks`、`reading_order`。
- `Block`：`bbox`、`kind`（`Unknown` / `Text(String)` / `Image{resource,alt}` / `Formula(FormulaNode)` / `Table{rows,columns,row_spans,column_widths}`）、`lines`、`reading_order`。
- Table `row_spans`：row-major 的 `rows*columns` 长度（per-cell）；`0` 表示合并续格，非续格 `>1` 表示纵向跨度，起始格右侧连续的 `0` 表示横向跨度；`pagella_ir::decode_table_merges(rows, columns, row_spans)` 解码为 `(start_row, start_col, end_row, end_col)` 合并区域。
- `Line`：`bbox`、`baseline`、`glyphs`、`text`、`style`。
- `Glyph`：`bbox`、`origin`、`character`、`advance`、`resource`。
- `Style`：`font`、`font_size`、`color`、`tracking`、`horizontal_scale`、`line_height`、`text_align`、`text_indent`。
- `Annotation`：`page`、`kind`、`rect`、`contents`、`alt`、`block`、`resource`。

## 来源与损失审计

- `SourceFormat`（`crates/pagella-ir/src/source.rs`）：`Unknown|Docx|Xlsx|Pptx|Pdf|Ofd|Epub|Caj|Kdh|Wps|Et|Dps|Uof|Md|Html|Txt|Json`，提供 `label()` 与 `from_extension()`。
- `LossRecord` / `ConversionLoss`：每次转换中丢失或近似的语义（如 `images_omitted`、`font_subset`）按 `kind`/`path`/`message` 记录，使 `pagella interop --matrix` 的语义等价判定可审计。
- XLSX 元数据标记（可选，向后兼容）：`Annotation { kind: Other, alt: Some("xlsx-meta:<sheet>"), page: Some(first_page), contents: json }` 保存数字格式、公式文本/缓存值/数组公式与动态数组溢出标记（`array` = `ref`）、冻结窗格 `<pane>` 属性、行高、显式 `<rowBreaks>`、每格 `style_id` 以及 `conditional_formats`/`data_validations`/`auto_filter` 原始 XML 片段；`Annotation { alt: "xlsx-styles", contents: raw xml }` 保存原始 `xl/styles.xml`（字体/填充/边框/对齐/主题色/`dxfs` 等），writer 优先原样写回并用 `style_id` 作单元格 `s=`；`xl/drawings/*` 的图片 anchor（`oneCellAnchor`/`twoCellAnchor`）解析为 IR `Image` block 与 `ResourceRef`（名称 `xl/media/*`），`xlsx_to_ir_with_images` 同时返回媒体字节供 CLI 写 PDF/PPTX/xlsx；图表 anchor 与 chartsheet 解析 `xl/charts/chart*.xml` 标题/类型/系列数以及 `c:ser` 系列名、`c:cat` 类别、`c:val`/`c:yVal` 数值缓存，产出 `Chart: <title> (<type>, N series); Categories: ...; Series: <name>: v1, v2` `Text` 占位块并记 `xlsx_chart_placeholder`（缺失/不可解析记 `xlsx_chart_omitted`），chartsheet 生成 `Sheet: <name>` + 图表占位页；`xl/pivotTables/*.xml` 记 `xlsx_pivot_omitted`，`xl/vbaProject.bin` 记 `xlsx_vba_omitted`，未引用/不支持 drawing 记 `xlsx_drawing_omitted`，独立媒体记 `xlsx_image_omitted`；sheet XML 按 `<row>` 片段逐行解析（主解析与跨表预扫描均不构建整张 sheet 的 XML DOM）；富文本 run 解析 `b`/`i`/`color`/`sz`/`u`/`strike`/`rFonts`/`vertAlign`/`highlight`/`shd`（inlineStr/sharedStrings 文本按所有 `<t>` 拼接），仅字体族在 PDF 侧记 `xlsx_rich_text_omitted`，数字格式颜色记 `xlsx_number_format_color_omitted`，外部超链接解析为单元格样式 `link` 并生成 PDF `/Subtype /Link`，无外部目标的超链接记 `xlsx_hyperlink_omitted`；`<f t="array">` 记 `xlsx_array_formula_approximated`（多格 `ref` 的顶层数组常量/区域结果溢出写入对应单元格，单格或标量仍写左上格），公式含外部工作簿引用时逐公式判断：有 `xl/externalLinks/*` 缓存值记 `xlsx_external_reference_cached`，否则记 `xlsx_external_reference_omitted`；`xl/externalLinks/*` 与 rels 原文写入 `Annotation { alt: "xlsx-external-links", contents: {"parts":[{"path","xml","rels_path","rels_xml"}]} }`，XLSX 写回恢复 `externalReferences`/`externalLinks` 部件；普通公式返回多值时按行列溢出并记 `xlsx_dynamic_array_spilled`，目标与占用单元格/公式/合并区域/已有溢出/工作表边界冲突时写 `#SPILL!` 并记 `xlsx_spill_conflict`；`TEXT` 格式颜色 token 记 `xlsx_text_format_color_omitted`；解析后的逐格视觉样式（加粗/斜体/颜色/字号、实心填充及渐变/图案近似填充、逐边边框 `border_sides`、水平/垂直对齐、条件格式 `cellIs` dxf、`colorScale` 插值填充、`dataBar` 近似填充、`containsText`/`beginsWith`/`endsWith` 等、超链接 `link`）写入 `Annotation { kind: Other, alt: Some("xlsx-cell-styles:<sheet>"), page, block: Some(table_block_index), contents: json }`（`{"rows": [null | {"<col>": {...}}], "row_heights": {"<row>": "<ht>"}}`）；富文本 run 写入 `Annotation { alt: "xlsx-rich-text:<sheet>", page, block: Some(table_block_index), contents: {"rows": [null | {"<col>": [{"text","bold","italic","color","font_size","underline","strike","vert_align","font_family","highlight","shading"}]}]} }`，XLSX 写回保留 `<is><r><rPr>...` runs；图表有数值系列时额外产出 `Image` block（资源名 `chart:<chart path>`，PNG 由纯 Rust 编码器按 bar/line/scatter/pie/doughnut/area/radar 绘制，支持 stacked/percentStacked、series 颜色、ASCII 标题/类别/数值标签/图例与坐标轴网格）并保留文本摘要 `Text` block。PDF/PPTX writer 消费上述标记渲染样式（PDF 消费 `row_spans` 合并续格、按 print area `col_start` 对齐列宽、合并高度按页面截断；PPTX 写 `<a:tr h>`/`<a:bodyPr anchor>`/run 级样式）；`wrapText`/非默认字体族/非实心 pattern/对角线边框/`dxfs`/渐变等未渲染细节以 `xlsx_style_omitted` 消息分级记录（xlsx writer 仍通过 `xlsx-styles`/`style_id` 原样保留）；数字格式颜色记 `xlsx_number_format_color_omitted`，超链接记 `xlsx_hyperlink_omitted`，不支持的条件格式规则记 `xlsx_conditional_format_omitted`，`dataBar` 近似为实心填充记 `xlsx_conditional_format_approximated`；无标记旧 IR 仍按纯值/最小样式写出。
- DOCX 辅助部件来源标记（可选，向后兼容）：`Annotation { kind: Other, alt: Some("docx-aux:<part>"), block: Some(block_index), contents: text }` 指向页内 `Text` 块；writer 按 `<part>` 回写 `word/header*.xml`/`footer*.xml`/`footnotes.xml`/`endnotes.xml`/`comments.xml` 及 rels/`sectPr` 引用，无标记的旧 IR 仍按正文输出。辅助文本中的 `{{PAGE}}`/`{{NUMPAGES}}` 占位标记读写为 `w:fldSimple` PAGE/NUMPAGES 域。
- DOCX 引用与多节元数据（可选，向后兼容）：正文段落中的 `{{FN:<id>}}`/`{{EN:<id>}}`/`{{CM:<id>}}` 占位标记读写为 `w:footnoteReference`/`w:endnoteReference`/`w:commentReference`；简单域与超链接映射为 `{{FLD:<kind>|<instr>|<display>}}`（kind 为 TOC/REF/HYPERLINK，`|`/`}`/`%` 等按 `%XX` 转义），docx writer 写回 `w:fldSimple w:instr=...`；`pagella_ir::render_text_placeholders` 在 PDF/PPTX/EPUB/OFD 消费端剥离 FN/EN/CM 标记并把 FLD 标记还原为 display 文本。`Annotation { alt: "docx-aux-info:<part>", block: Some(block_index), contents: json }` 保存脚注/尾注/批注的 `id`/`author`/`date`/`initials`；`Annotation { alt: "docx-sections", contents: json }` 保存各节 `break_after_block`、`type`（分节类型）、`title_pg`、`even_and_odd_headers`、`col_items`（`<w:col>` 不等宽/间距）、按源顺序的 `headers`/`footers` `[w:type, part]` 引用以及 `pg_sz`/`pg_mar`/`cols` 有序属性（`w:` 前缀属性），并额外以 `docx-header-ref:<section>:<type>` / `docx-footer-ref:<section>:<type>` Annotation（contents 为 part 路径）供非 PDF writer 解析 running 页眉页脚；docx reader 按各节 `pgSz`（twips/20）把正文切分为多个 IR `Page`（尺寸随节，缺省 595×842），writer 据此写出段落级/最终 `w:sectPr` 与页面属性，PDF writer 读取该 Annotation 的 `pg_mar` 作为每页版心边距与页眉页脚距离、读取 `cols`（`w:num`/`w:space`）做等宽分栏（1–4 栏），按 `headers`/`footers` 的 `[w:type, part]` 与 `docx-aux:<part>` 文本按节类型（default/first/even）在每页顶部/底部渲染 running 页眉页脚，并把正文 `{{FN/EN/CM:id}}` 引用的脚注/尾注/批注文本放到该页底部，最后按 layout 页替换 `{{PAGE}}`/`{{NUMPAGES}}` 为当前页码/总页数；无该标记的旧 IR 仍按单节 fallback/72pt 边距写出。PPTX/EPUB/OFD writer 通过 `render_text_placeholders_for_page` 展开 `{{PAGE}}`/`{{NUMPAGES}}`。简单域与复杂域 `instrText` 形式的 TOC/REF/HYPERLINK/SEQ/DATE/IF 都会识别为 `{{FLD:...}}` 占位（无法识别的域保留缓存文本降级）；第 67 轮起 SEQ 自动编号、IF 条件重算；第 71 轮起 SEQ 支持 `\r` 重启/`\c` 重复/`\h` 隐藏（未知开关保留缓存并记 `docx_field_switch_ignored`），IF 支持 `AND`/`OR`/`NOT` 与嵌套括号比较，DATE 按当前 UTC 日期和 `\@` 模式求值（失败保留缓存并记 `docx_field_cached`），TOC/REF/HYPERLINK 缓存文本记 `docx_field_cached`，页眉页脚中的 DATE/SEQ/IF 域同步求值；第 72 轮起正文复杂域用栈式解析（嵌套域折入外层并只输出外层 `{{FLD:...}}`），`SEQ \s n` 按 `w:outlineLvl`/`Heading N` 标题级别重启，DATE 支持 `MMMM`/`MMM` 月名与 `AM/PM`/`A/P`，文本框读取最近 `wp:anchor` 的 `positionH`/`positionV` `posOffset` 坐标并排除嵌套 `txbxContent` 文本避免重复；PDF writer 支持 `continuous` 连续分节、`evenPage`/`oddPage` 空白页、`col_items` 不等宽分栏与每列 `w:space`、短节末页均衡（含表格文字与图片）、`w:sep` 分隔线、header/footer 跨节继承与文本框按节归位，共享页按页内各节分别选择并去重页眉页脚，`title_pg`/`even_and_odd_headers` 门控 `first`/`even` 选择，空白奇偶页按前一节版式与页眉规则渲染并计入页码；`pagella_ir::docx_running_aux` 为 PPTX/EPUB/OFD 解析每输出页 running 页眉页脚、引用脚注/尾注/批注文本与需跳过的辅助块（含被引用脚注/批注），非 PDF writer 在引用所在输出页底部渲染脚注文本（脚注 `[id] 文本`、批注 `[Comment id by author (date)] 文本`）；第 73 轮：`pagella_ir::docx_page_mapping_losses` 用与 PDF 相同的版式/列高估算检测长节溢出并返回 `docx_page_mapping_approximated` `LossRecord`，`docx_sections_can_merge`/`docx_parity_blank_required` 同时被 PDF layout 与非 PDF 页计划调用；`DocxRunningAux` 新增 `inline_notes`（按输出页映射 `(kind,id)` 到内联文本），`render_text_placeholders_for_page_with_aux` 展开脚注连续编号 `[1]` 与批注 `[Comment id by author (date)]` 内联锚点，非 PDF 脚注文本按文档顺序连续编号；文本框支持 `wp:anchor` `align`/`relativeFrom`/`wp:inline` `wp:extent` 并对层级/环绕记 `docx_textbox_anchor_approximated` loss；DATE 支持 `dddd`/`ddd` 星期名并记 `docx_date_timezone_utc` loss；`pagella_ir::docx_output_pages` 按 `docx-sections` 计算非 PDF 输出页计划（连续分节兼容版式合并、`evenPage`/`oddPage` 空白页沿用前一节页面尺寸与页眉页脚奇偶规则），PPTX/EPUB/OFD 按输出页组合源 IR 页并输出空白页，`{{PAGE}}`/`{{NUMPAGES}}` 与输出页数一致；docx writer 回写 `w:type`/`w:titlePg`/`w:col` 与 `word/settings.xml` 的 `w:evenAndOddHeaders`。

## 读写合同

`crates/pagella-ir/src/spec.rs` 定义：

```rust
pub trait DocReader {
    fn format() -> SourceFormat;
    fn read(bytes: &[u8]) -> Result<Document, IrError>;
}
pub trait DocWriter {
    fn format() -> SourceFormat;
    fn write(document: &Document) -> Result<Vec<u8>, IrError>;
}
```

已接入：
- `pagella-pdf::Document` 实现 `DocReader`（`SourceFormat::Pdf`，`pdf_to_ir`，记录 `images_omitted` 损失）；
- `pagella-write::doc_writer::PdfWriter` 实现 `DocWriter`（`SourceFormat::Pdf`，`ir_to_pdf`）。

单测 `doc_writer::tests::pdf_round_trip_through_doc_reader_and_writer` 验证 PDF → IR → PDF 往返。

## 自研来源与边界

- 模型与合同全部自研，无第三方 IR schema 拷贝；坐标系（pt、左上原点、y 向下）与单位（twip/pt/mm）在 `docs/spec/units.md` 统一。
- `pgir` 二进制骨架解码器与 `doc-ir` v1 文档模型并存；骨架解码器仅用于 fuzz 与老测试，不代表完整 v1 序列化。
- `corpus/ir-interop/`：10 组 × 4 格式（docx/pdf/pptx/epub）自研语料，`scripts/verify_ir_interop.py` 40/40；`pagella convert --list [--json]` 输出输入/输出格式矩阵；`pagella interop --matrix` 5 格式 25 格全 pass，另有 `Format::Xlsx` 单格式 1 格值等价往返；`bench --suite interop` 25 例。
