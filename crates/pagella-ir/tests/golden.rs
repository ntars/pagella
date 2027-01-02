//! Golden snapshot tests for the pre-freeze document IR model.

use pagella_ir::source::{ConversionLoss, SourceFormat};
use pagella_ir::{
    Annotation, AnnotationKind, Block, BlockKind, Color, Document, FormulaNode, FormulaSource,
    Glyph, Line, Page, Point, Rect, ResourceKind, ResourceRef, Style, TextAlign,
};
use std::fs;
use std::path::PathBuf;

fn n(value: f64) -> String {
    format!("{value:.3}")
}

fn point_text(point: Point) -> String {
    format!("({}, {})", n(point.x), n(point.y))
}

fn rect_text(rect: Rect) -> String {
    format!(
        "[{}, {}, {}, {}]",
        n(rect.x),
        n(rect.y),
        n(rect.width),
        n(rect.height)
    )
}

fn resource_text(resource: &ResourceRef) -> String {
    format!("{:?}:{}", resource.kind, resource.name)
}

fn kind_text(kind: &BlockKind) -> String {
    match kind {
        BlockKind::Unknown => "unknown".to_owned(),
        BlockKind::Text(text) => format!("text:{text:?}"),
        BlockKind::Image { resource, alt } => format!(
            "image:resource={}: alt={alt:?}",
            resource
                .as_ref()
                .map(resource_text)
                .unwrap_or_else(|| "none".to_owned())
        ),
        BlockKind::Formula(formula) => format!(
            "formula:text={:?},display={},source={:?}",
            formula.text, formula.display, formula.source
        ),
        BlockKind::Table {
            rows,
            columns,
            row_spans: _,
            column_widths: _,
        } => format!("table:{rows}x{columns}"),
    }
}

fn render(document: &Document) -> String {
    let mut output = String::new();
    output.push_str("IR-SNAPSHOT 0\n");
    output.push_str(&format!("resources {}\n", document.resources.len()));
    for resource in &document.resources {
        output.push_str(&format!("resource {}\n", resource_text(resource)));
    }
    output.push_str(&format!("annotations {}\n", document.annotations.len()));
    for annotation in &document.annotations {
        output.push_str(&format!(
            "annotation page={} kind={:?} rect={} block={:?} resource={} contents={:?} alt={:?}\n",
            annotation.page,
            annotation.kind,
            rect_text(annotation.rect),
            annotation.block,
            annotation
                .resource
                .as_ref()
                .map(resource_text)
                .unwrap_or_else(|| "none".to_owned()),
            annotation.contents,
            annotation.alt
        ));
    }
    output.push_str(&format!("pages {}\n", document.pages.len()));
    for page in &document.pages {
        output.push_str(&format!(
            "page {}x{} reading={:?}\n",
            n(page.width),
            n(page.height),
            page.reading_order
        ));
        for block in &page.blocks {
            output.push_str(&format!(
                "  block rect={} order={} kind={} lines={}\n",
                rect_text(block.bbox),
                block.reading_order,
                kind_text(&block.kind),
                block.lines.len()
            ));
            for line in &block.lines {
                output.push_str(&format!(
                    "    line rect={} baseline={} text={:?} glyphs={} style=font:{:?},size:{},color:({},{},{}),tracking:{},scale:{},line_height:{},align:{:?},indent:{}\n",
                    rect_text(line.bbox),
                    n(line.baseline),
                    line.text,
                    line.glyphs.len(),
                    line.style.font.as_ref().map(resource_text),
                    n(line.style.font_size),
                    n(line.style.color.red),
                    n(line.style.color.green),
                    n(line.style.color.blue),
                    n(line.style.tracking),
                    n(line.style.horizontal_scale),
                    n(line.style.line_height),
                    line.style.text_align,
                    n(line.style.text_indent)
                ));
                for glyph in &line.glyphs {
                    output.push_str(&format!(
                        "      glyph rect={} origin={} char={:?} advance={} font={:?}\n",
                        rect_text(glyph.bbox),
                        point_text(glyph.origin),
                        glyph.character,
                        n(glyph.advance),
                        glyph.resource.as_ref().map(resource_text)
                    ));
                }
            }
        }
    }
    output
}

fn empty_document() -> Document {
    Document::default()
}

fn text_document() -> Document {
    let font = ResourceRef {
        kind: ResourceKind::Font,
        name: "F1".to_owned(),
        ..Default::default()
    };
    Document {
        pages: vec![Page {
            width: 200.0,
            height: 100.0,
            reading_order: vec![0],
            blocks: vec![Block {
                bbox: Rect::new(10.0, 60.0, 12.0, 12.0),
                kind: BlockKind::Text("Hi".to_owned()),
                reading_order: 0,
                lines: vec![Line {
                    bbox: Rect::new(10.0, 60.0, 12.0, 12.0),
                    baseline: 70.0,
                    text: "Hi".to_owned(),
                    style: Style {
                        font: Some(font.clone()),
                        font_size: 12.0,
                        color: Color {
                            red: 0.0,
                            green: 0.0,
                            blue: 1.0,
                        },
                        tracking: 0.5,
                        horizontal_scale: 1.0,
                        line_height: 1.5,
                        text_align: TextAlign::Center,
                        text_indent: 12.0,
                    },
                    glyphs: vec![
                        Glyph {
                            bbox: Rect::new(10.0, 60.0, 6.0, 12.0),
                            origin: Point { x: 10.0, y: 70.0 },
                            character: 'H',
                            advance: 6.0,
                            resource: Some(font.clone()),
                        },
                        Glyph {
                            bbox: Rect::new(16.0, 60.0, 6.0, 12.0),
                            origin: Point { x: 16.0, y: 70.0 },
                            character: 'i',
                            advance: 6.0,
                            resource: Some(font),
                        },
                    ],
                }],
            }],
        }],
        resources: vec![ResourceRef {
            kind: ResourceKind::Font,
            name: "F1".to_owned(),
            ..Default::default()
        }],
        annotations: Vec::new(),
        source_format: SourceFormat::Unknown,
        losses: ConversionLoss::default(),
    }
}

fn multi_page_document() -> Document {
    let mut document = text_document();
    document.pages.push(Page {
        width: 300.0,
        height: 400.0,
        reading_order: vec![1, 0],
        blocks: vec![
            Block {
                bbox: Rect::new(5.0, 5.0, 10.0, 10.0),
                kind: BlockKind::Unknown,
                reading_order: 1,
                lines: Vec::new(),
            },
            Block {
                bbox: Rect::new(20.0, 30.0, 40.0, 20.0),
                kind: BlockKind::Image {
                    resource: Some(ResourceRef {
                        kind: ResourceKind::Image,
                        name: "Im1".to_owned(),
                        ..Default::default()
                    }),
                    alt: Some("Logo".to_owned()),
                },
                reading_order: 0,
                lines: Vec::new(),
            },
        ],
    });
    document.resources.push(ResourceRef {
        kind: ResourceKind::Image,
        name: "Im1".to_owned(),
        ..Default::default()
    });
    document
}

fn formula_document() -> Document {
    Document {
        pages: vec![Page {
            width: 400.0,
            height: 300.0,
            reading_order: vec![0, 1, 2],
            blocks: vec![
                Block {
                    bbox: Rect::new(20.0, 10.0, 80.0, 20.0),
                    kind: BlockKind::Formula(FormulaNode {
                        text: "a^2+b^2=c^2".to_owned(),
                        display: true,
                        source: FormulaSource::Omml,
                        raw: None,
                    }),
                    reading_order: 0,
                    lines: Vec::new(),
                },
                Block {
                    bbox: Rect::new(20.0, 50.0, 200.0, 80.0),
                    kind: BlockKind::Table {
                        rows: 3,
                        columns: 4,
                        row_spans: Vec::new(),
                        column_widths: Vec::new(),
                    },
                    reading_order: 1,
                    lines: Vec::new(),
                },
                Block {
                    bbox: Rect::new(20.0, 150.0, 100.0, 40.0),
                    kind: BlockKind::Image {
                        resource: None,
                        alt: None,
                    },
                    reading_order: 2,
                    lines: Vec::new(),
                },
            ],
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: SourceFormat::Unknown,
        losses: ConversionLoss::default(),
    }
}

fn annotated_document() -> Document {
    let font = ResourceRef {
        kind: ResourceKind::Font,
        name: "F1".to_owned(),
        ..Default::default()
    };
    Document {
        pages: vec![Page {
            width: 200.0,
            height: 100.0,
            blocks: Vec::new(),
            reading_order: Vec::new(),
        }],
        resources: vec![font.clone()],
        annotations: vec![
            Annotation {
                page: 0,
                kind: AnnotationKind::Link,
                rect: Rect::new(10.0, 20.0, 30.0, 10.0),
                contents: "Go".to_owned(),
                alt: None,
                block: None,
                resource: None,
            },
            Annotation {
                page: 0,
                kind: AnnotationKind::Note,
                rect: Rect::new(50.0, 20.0, 20.0, 20.0),
                contents: "Note".to_owned(),
                alt: Some("Note alt".to_owned()),
                block: Some(0),
                resource: Some(font.clone()),
            },
            Annotation {
                page: 0,
                kind: AnnotationKind::FormField,
                rect: Rect::new(80.0, 20.0, 60.0, 20.0),
                contents: String::new(),
                alt: Some("Field title".to_owned()),
                block: None,
                resource: None,
            },
        ],
        source_format: SourceFormat::Unknown,
        losses: ConversionLoss::default(),
    }
}

#[test]
fn golden_snapshots_match_or_update() {
    type SnapshotCase = (&'static str, fn() -> Document);
    let cases: [SnapshotCase; 5] = [
        ("empty", empty_document),
        ("text", text_document),
        ("multi_page", multi_page_document),
        ("formula_and_blocks", formula_document),
        ("annotations", annotated_document),
    ];
    let update = std::env::var("UPDATE_GOLDENS").is_ok_and(|value| value == "1");
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden");
    for (name, build) in cases {
        let path = directory.join(format!("{name}.snap"));
        let actual = render(&build());
        if update {
            fs::write(&path, actual).expect("write golden snapshot");
            continue;
        }
        let expected = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("missing golden {}: {error}", path.display()))
            .replace("\r\n", "\n");
        assert_eq!(actual, expected, "golden snapshot changed: {name}");
    }
}
