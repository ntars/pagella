//! Round 70 regression tests for charts, rich text decorations and conditional formats.

use std::io::{Cursor, Read, Write};

use pagella_ir::BlockKind;
use pagella_xlsx::xlsx_to_ir;
use pagella_xlsx::xlsx_to_ir_with_images;
use zip::ZipArchive;

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut buf));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            zip.start_file(name, options).unwrap();
            zip.write_all(data).unwrap();
        }
    }
    buf
}

fn annotation<'a>(ir: &'a pagella_ir::Document, alt: &str) -> Option<&'a str> {
    ir.annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some(alt))
        .map(|annotation| annotation.contents.as_str())
}

fn decode_stored_png(png: &[u8]) -> (usize, usize, Vec<u8>) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap()) as usize;
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap()) as usize;
    let mut offset = 33usize;
    let mut raw = Vec::new();
    while offset + 8 <= png.len() {
        let length = u32::from_be_bytes(png[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &png[offset + 4..offset + 8];
        let data = &png[offset + 8..offset + 8 + length];
        if kind == b"IDAT" {
            let mut position = 2usize;
            while position + 5 <= data.len() {
                let length =
                    u16::from_le_bytes(data[position + 1..position + 3].try_into().unwrap())
                        as usize;
                raw.extend_from_slice(&data[position + 5..position + 5 + length]);
                position += 5 + length;
            }
            break;
        }
        offset += 12 + length;
    }
    let row_bytes = width * 3;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in 0..height {
        rgb.extend_from_slice(
            &raw[row * (row_bytes + 1) + 1..row * (row_bytes + 1) + 1 + row_bytes],
        );
    }
    (width, height, rgb)
}

fn pixel(rgb: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
    let index = (y * width + x) * 3;
    [rgb[index], rgb[index + 1], rgb[index + 2]]
}

#[test]
fn rich_text_decorations_roundtrip_and_annotations() {
    let bytes = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><u/><strike/><rFonts ascii="Arial"/><vertAlign val="superscript"/><highlight val="yellow"/></rPr><t>Decor</t></r><r><rPr><shd fill="FF00FF00"/></rPr><t> Shade</t></r></is></c></row></sheetData></worksheet>"#.as_slice(),
        ),
    ]);
    let ir = xlsx_to_ir(&bytes).expect("read decorated rich text");
    let contents = annotation(&ir, "xlsx-rich-text:Sheet1").expect("rich annotation");
    for needle in [
        "\"underline\":true",
        "\"strike\":true",
        "\"vert_align\":\"superscript\"",
        "\"font_family\":\"Arial\"",
        "\"highlight\":[255,255,0]",
        "\"shading\":[0,255,0]",
    ] {
        assert!(contents.contains(needle), "missing {needle}: {contents}");
    }
    assert!(
        ir.losses
            .records
            .iter()
            .any(|loss| loss.kind == "xlsx_rich_text_omitted"
                && loss.message.contains("font family")),
        "font family loss missing: {:?}",
        ir.losses.records
    );
    let written = pagella_xlsx::write::ir_to_xlsx(&ir).expect("write decorated rich text");
    let mut archive = ZipArchive::new(Cursor::new(written)).expect("open output");
    let mut sheet = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1")
        .read_to_string(&mut sheet)
        .expect("read sheet1");
    for needle in [
        "<u/>",
        "<strike/>",
        "<rFonts ascii=\"Arial\"/>",
        "<vertAlign val=\"superscript\"/>",
        "<highlight val=\"yellow\"/>",
        "<shd fill=\"FF00FF00\"/>",
    ] {
        assert!(sheet.contains(needle), "missing {needle}: {sheet}");
    }
}

#[test]
fn conditional_formatting_color_scale_and_data_bar() {
    let bytes = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/styles.xml",
            br#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>0</v></c><c r="B1"><v>10</v></c></row><row r="2"><c r="A2"><v>50</v></c><c r="B2"><v>20</v></c></row><row r="3"><c r="A3"><v>100</v></c><c r="B3"><v>30</v></c></row></sheetData><conditionalFormatting sqref="A1:A3"><cfRule type="colorScale" priority="1"><colorScale><cfvo type="min"/><cfvo type="max"/><color rgb="FFFF0000"/><color rgb="FF00FF00"/></colorScale></cfRule></conditionalFormatting><conditionalFormatting sqref="B1:B3"><cfRule type="dataBar" priority="2"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule></conditionalFormatting></worksheet>"#.as_slice(),
        ),
    ]);
    let ir = xlsx_to_ir(&bytes).expect("read conditional formats");
    let contents = annotation(&ir, "xlsx-cell-styles:Sheet1").expect("cell styles annotation");
    for needle in [
        "\"fill\":[255,0,0]",
        "\"fill\":[128,128,0]",
        "\"fill\":[0,255,0]",
        "\"fill\":[99,142,198]",
    ] {
        assert!(contents.contains(needle), "missing {needle}: {contents}");
    }
    assert!(
        ir.losses
            .records
            .iter()
            .any(|loss| loss.kind == "xlsx_conditional_format_approximated"),
        "data bar approximation loss missing: {:?}",
        ir.losses.records
    );
}

#[test]
fn chart_png_has_title_axes_legend_and_series_color() {
    let bytes = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Chart1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/chartsheets/sheet1.xml",
            br#"<?xml version="1.0"?><chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetViews><sheetView workbookViewId="0"/></sheetViews><drawing r:id="rId1"/></chartsheet>"#.as_slice(),
        ),
        (
            "xl/chartsheets/_rels/sheet1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing2.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/drawings/drawing2.xml",
            br#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="1828800" cy="914400"/><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 2"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rIdChart2"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#.as_slice(),
        ),
        (
            "xl/drawings/_rels/drawing2.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdChart2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart2.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/charts/chart2.xml",
            br#"<?xml version="1.0"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:areaChart><c:grouping val="standard"/><c:ser><c:idx val="0"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx><c:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></c:spPr><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>5</c:v></c:pt><c:pt idx="1"><c:v>6</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:areaChart></c:plotArea></c:chart></c:chartSpace>"#.as_slice(),
        ),
    ]);
    let (ir, media) = xlsx_to_ir_with_images(&bytes).expect("read area chart");
    let chart_image = ir.pages[0]
        .blocks
        .iter()
        .find_map(|block| match &block.kind {
            BlockKind::Image {
                resource: Some(resource),
                ..
            } if resource.name.starts_with("chart:") => Some(resource.name.clone()),
            _ => None,
        })
        .expect("chart image block");
    let png = media.get(&chart_image).expect("chart PNG");
    let (width, height, rgb) = decode_stored_png(png);
    assert_eq!((width, height), (480, 320), "chart image dimensions");
    assert_eq!(
        pixel(&rgb, width, 42, 300),
        [255, 0, 0],
        "legend swatch must use series color"
    );
    let dark_title = (0..20).any(|y| {
        (0..width).any(|x| {
            let [red, green, blue] = pixel(&rgb, width, x, y);
            red < 80 && green < 80 && blue < 80
        })
    });
    assert!(dark_title, "chart title text pixels missing");
}
#[test]
fn external_hyperlink_becomes_cell_link_without_omission_loss() {
    let bytes = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/doc" TargetMode="External"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Link</t></is></c></row></sheetData><hyperlinks><hyperlink ref="A1" r:id="rId1"/></hyperlinks></worksheet>"#.as_slice(),
        ),
    ]);
    let ir = xlsx_to_ir(&bytes).expect("read hyperlink");
    let contents = annotation(&ir, "xlsx-cell-styles:Sheet1").expect("cell styles annotation");
    assert!(
        contents.contains("\"link\":\"https://example.com/doc\""),
        "link missing: {contents}"
    );
    assert!(
        !ir.losses
            .records
            .iter()
            .any(|loss| loss.kind == "xlsx_hyperlink_omitted"),
        "external hyperlink must not be reported omitted: {:?}",
        ir.losses.records
    );
}

#[test]
fn gradient_and_pattern_fills_are_approximated() {
    let bytes = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/styles.xml",
            br#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><gradientFill><stop position="0"><color rgb="FFFF0000"/></stop><stop position="1"><color rgb="FF0000FF"/></stop></gradientFill></fill><fill><patternFill patternType="gray125"><fgColor rgb="FF00FF00"/></patternFill></fill></fills><borders count="1"><border/></borders><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="0" fillId="1" borderId="0"/><xf numFmtId="0" fontId="0" fillId="2" borderId="0"/></cellXfs></styleSheet>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1"><v>1</v></c><c r="B1" s="2"><v>2</v></c></row></sheetData></worksheet>"#.as_slice(),
        ),
    ]);
    let ir = xlsx_to_ir(&bytes).expect("read gradient/pattern");
    let contents = annotation(&ir, "xlsx-cell-styles:Sheet1").expect("cell styles annotation");
    assert!(
        contents.contains("\"fill\":[128,0,128]"),
        "gradient fill missing: {contents}"
    );
    assert!(
        contents.contains("\"fill\":[0,255,0]"),
        "pattern fill missing: {contents}"
    );
    assert!(
        ir.losses
            .records
            .iter()
            .any(|loss| loss.kind == "xlsx_style_omitted" && loss.message.contains("gradient_fill")),
        "gradient loss missing: {:?}",
        ir.losses.records
    );
}
