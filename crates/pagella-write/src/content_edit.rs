//! Page content-stream additions: text blocks and raster images.

use pagella_pdf::Document;
use pagella_pdf::lexer::{Lexer, Token};
use pagella_pdf::object::{Dict, ObjRef, Object, Stream};

use crate::{ObjectUpdate, WriteError, next_object_number, serialize_object};

/// A single-line text block drawn with Helvetica on a page.
#[derive(Debug, Clone)]
pub struct TextBlock {
    /// Zero-based target page index.
    pub page: usize,
    /// Baseline position `[x, y]` in page user space.
    pub position: [f64; 2],
    /// Font size in text-space units.
    pub size: f64,
    /// ASCII/Latin-1 text (32..=126 only).
    pub text: String,
    /// RGB fill color components in 0..=1.
    pub color: [f64; 3],
}

/// Byte-level text replacement inside simple page content streams.
#[derive(Debug, Clone)]
pub struct TextReplacement {
    /// Zero-based target page index.
    pub page: usize,
    /// Exact decoded PDF string bytes to replace.
    pub target: String,
    /// Replacement string bytes.
    pub replacement: String,
}

fn emit_content_token(
    token: Token,
    output: &mut Vec<u8>,
    target: &[u8],
    replacement: &[u8],
    changed: &mut bool,
) -> bool {
    match token {
        Token::Eof => return false,
        Token::Keyword(keyword) => {
            output.extend_from_slice(keyword.as_bytes());
        }
        Token::ArrayOpen => output.push(b'['),
        Token::ArrayClose => output.push(b']'),
        Token::DictOpen => output.extend_from_slice(b"<<"),
        Token::DictClose => output.extend_from_slice(b">>"),
        Token::String(bytes) => {
            let replacement = if bytes == target {
                *changed = true;
                replacement.to_vec()
            } else {
                bytes
            };
            output.extend_from_slice(&serialize_object(&Object::String(replacement)));
        }
        Token::Integer(value) => output.extend_from_slice(value.to_string().as_bytes()),
        Token::Real(value) => output.extend_from_slice(pdf_number(value).as_bytes()),
        Token::Name(name) => {
            output.extend_from_slice(&serialize_object(&Object::Name(name)));
        }
        Token::Bool(value) => output.extend_from_slice(&serialize_object(&Object::Bool(value))),
        Token::Null => output.extend_from_slice(b"null"),
    }
    output.push(b' ');
    true
}

/// Estimated geometry impact of a text replacement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplacementFit {
    /// Extracted target span width in page user space.
    pub target_width: f64,
    /// Width available from the target start to the page edge.
    pub available_width: f64,
    /// Width estimated by scaling the target width by character-count ratio.
    pub predicted_width: f64,
    /// Whether the estimated replacement exceeds the available width.
    pub overflow: bool,
    /// Target text origin in page user space.
    pub origin: [f64; 2],
    /// Estimated target font size from its extracted bbox.
    pub font_size: f64,
    /// Font size that fits the available width, clamped to 25%..=100%.
    pub shrink_font_size: f64,
}

/// Estimates whether a replacement will exceed the target's available width.
///
/// The estimate uses the extracted target span bbox and scales its width by
/// replacement/target byte length. It is a conservative planning aid, not a
/// font-shaping measurement.
pub fn estimate_text_replacement_fit(
    document: &Document,
    replacement: &TextReplacement,
) -> Result<ReplacementFit, WriteError> {
    let pages = document
        .pages()
        .map_err(|error| WriteError::Invalid(error.to_string()))?;
    let page = pages.get(replacement.page).ok_or_else(|| {
        WriteError::Invalid(format!("page index {} is out of range", replacement.page))
    })?;
    let extracted = pagella_pdf::text_extract::extract_page_text_with_document(
        document,
        page,
        replacement.page,
    )
    .map_err(|error| WriteError::Invalid(error.to_string()))?;
    let span = extracted
        .spans
        .iter()
        .find(|span| span.text == replacement.target)
        .ok_or_else(|| WriteError::Invalid("target text was not found on page".to_owned()))?;
    let target_width = (span.bbox[2] - span.bbox[0]).max(0.0);
    let available_width = (extracted.width - span.bbox[0]).max(0.0);
    let ratio = replacement.replacement.len() as f64 / replacement.target.len() as f64;
    let predicted_width = target_width * ratio;
    let font_size = ((span.bbox[3] - span.bbox[1]).abs() * 0.8).max(1.0);
    let scale = if predicted_width > 0.0 {
        (available_width / predicted_width).clamp(0.25, 1.0)
    } else {
        1.0
    };
    Ok(ReplacementFit {
        target_width,
        available_width,
        predicted_width,
        overflow: predicted_width > available_width,
        origin: [span.bbox[0], span.bbox[1]],
        font_size,
        shrink_font_size: font_size * scale,
    })
}

/// Reflows a replacement over multiple lines when it overflows the target width
/// (W-17 minimal paragraph wrap).
///
/// Removes the target text, splits the replacement greedily by characters per
/// line based on the target's average glyph width, and appends one text block
/// per line at `line_height = font_size * line_height_factor` below the origin.
/// Returns the saved PDF bytes and the number of lines placed.
pub fn reflow_text_replacement(
    document: &Document,
    replacement: &TextReplacement,
    line_height_factor: f64,
) -> Result<(Vec<u8>, usize), WriteError> {
    let fit = estimate_text_replacement_fit(document, replacement)?;
    let target_chars = replacement.target.chars().count().max(1) as f64;
    let char_width = if fit.target_width > 0.0 {
        fit.target_width / target_chars
    } else {
        fit.font_size * 0.5
    }
    .max(0.5);
    let chars_per_line = ((fit.available_width / char_width).floor() as usize).max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in replacement.replacement.chars() {
        if current.chars().count() >= chars_per_line {
            lines.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        return Err(WriteError::Invalid("replacement text is empty".to_owned()));
    }
    let (removal_updates, _) = remove_text_bytes(
        document,
        &TextRemoval {
            page: replacement.page,
            target: replacement.target.clone(),
        },
    )?;
    use crate::incremental_save;
    let mut bytes = incremental_save(document, &removal_updates, &Dict::new())?;
    let factor = if line_height_factor.is_finite() && line_height_factor > 0.0 {
        line_height_factor
    } else {
        1.2
    };
    for (index, line) in lines.iter().enumerate() {
        let current_doc = Document::open(bytes.clone())
            .map_err(|error| WriteError::Invalid(format!("reflow reopen failed: {error}")))?;
        let (updates, trailer) = add_text_block(
            &current_doc,
            &TextBlock {
                page: replacement.page,
                position: [
                    fit.origin[0],
                    fit.origin[1] - index as f64 * fit.font_size * factor,
                ],
                size: fit.font_size,
                text: line.clone(),
                color: [0.0, 0.0, 0.0],
            },
        )?;
        bytes = incremental_save(&current_doc, &updates, &trailer)?;
    }
    Ok((bytes, lines.len()))
}

/// Replaces exact string operands while copying `BI ... ID ... EI` inline
/// image blocks verbatim (W-17).
fn replace_outside_inline_images(
    data: &[u8],
    target: &[u8],
    replacement: &[u8],
) -> (Vec<u8>, bool) {
    let mut output = Vec::with_capacity(data.len());
    let mut changed = false;
    let mut cursor = 0usize;
    while let Some(bi) = find_word(data, cursor, b"BI") {
        let Some(id) = find_word(data, bi + 2, b"ID") else {
            break;
        };
        let Some(ei) = find_word(data, id + 2, b"EI") else {
            break;
        };
        replace_segment(
            &data[cursor..bi],
            &mut output,
            target,
            replacement,
            &mut changed,
        );
        output.extend_from_slice(&data[bi..ei + 2]);
        cursor = ei + 2;
    }
    replace_segment(
        &data[cursor..],
        &mut output,
        target,
        replacement,
        &mut changed,
    );
    (output, changed)
}

fn find_word(data: &[u8], from: usize, word: &[u8]) -> Option<usize> {
    if from >= data.len() {
        return None;
    }
    let mut pos = from;
    while let Some(rel) = data[pos..].windows(word.len()).position(|w| w == word) {
        let start = pos + rel;
        let before_ok = start == 0 || data[start - 1].is_ascii_whitespace();
        let after = start + word.len();
        let after_ok =
            after >= data.len() || data[after].is_ascii_whitespace() || data[after] == b'/';
        if before_ok && after_ok {
            return Some(start);
        }
        pos = start + 1;
    }
    None
}

fn replace_segment(
    segment: &[u8],
    output: &mut Vec<u8>,
    target: &[u8],
    replacement: &[u8],
    changed: &mut bool,
) {
    let mut lexer = Lexer::new(segment);
    while emit_content_token(lexer.next_token(), output, target, replacement, changed) {}
}

/// Replaces exact PDF string operands in unfiltered page content streams.
///
/// This supports simple text operators and refuses filtered content streams or
/// inline images; the replacement must be printable ASCII so the existing font
/// metrics remain valid.
pub fn replace_text_bytes(
    document: &Document,
    replacement: &TextReplacement,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if replacement.target.is_empty()
        || !replacement
            .target
            .bytes()
            .all(|byte| (32..=126).contains(&byte))
        || !replacement
            .replacement
            .bytes()
            .all(|byte| (32..=126).contains(&byte))
    {
        return Err(WriteError::Invalid(
            "text replacement requires a non-empty printable ASCII target and printable ASCII replacement".to_owned(),
        ));
    }
    let (_, _, page_dict) = page_for_edit(document, replacement.page)?;
    let contents = page_dict
        .get("Contents")
        .ok_or_else(|| WriteError::Invalid("page has no contents".to_owned()))?;
    let entries: Vec<Object> = match contents {
        Object::Reference(reference) => vec![Object::Reference(*reference)],
        Object::Array(items) => items.clone(),
        _ => {
            return Err(WriteError::Unsupported(
                "direct content streams are not supported for text replacement".to_owned(),
            ));
        }
    };
    let mut updates = Vec::new();
    let mut replaced_any = false;
    for entry in entries {
        let Object::Reference((number, _)) = entry else {
            return Err(WriteError::Unsupported(
                "direct content streams are not supported for text replacement".to_owned(),
            ));
        };
        let object = document
            .get_object(number)
            .map_err(|error| WriteError::Invalid(error.to_string()))?;
        let Some(stream) = object.as_stream() else {
            return Err(WriteError::Unsupported(
                "content object is not a stream".to_owned(),
            ));
        };
        let decoded;
        let data: &[u8] = if stream.dict.get("Filter").is_some() {
            match document.decode_stream_object(&Object::Reference((number, 0))) {
                Ok(bytes) => {
                    decoded = bytes;
                    &decoded
                }
                Err(error) => {
                    return Err(WriteError::Unsupported(format!(
                        "filtered content stream cannot be decoded: {error}"
                    )));
                }
            }
        } else {
            &stream.data
        };
        let (output, changed) = replace_outside_inline_images(
            data,
            replacement.target.as_bytes(),
            replacement.replacement.as_bytes(),
        );
        if !changed {
            continue;
        }
        replaced_any = true;
        let mut dict = stream.dict.clone();
        if dict.get("Filter").is_some() {
            dict.remove("Filter");
            dict.remove("DecodeParms");
        }
        dict.insert("Length", Object::Integer(output.len() as i64));
        updates.push(ObjectUpdate {
            number,
            generation: 0,
            object: Object::Stream(Stream { dict, data: output }),
        });
    }
    if !replaced_any {
        return Err(WriteError::Invalid(
            "target text was not found in page content streams".to_owned(),
        ));
    }
    Ok((updates, Dict::new()))
}

/// Byte-level removal of text from a simple page content stream.
#[derive(Debug, Clone)]
pub struct TextRemoval {
    /// Zero-based target page index.
    pub page: usize,
    /// Exact decoded PDF string bytes to remove.
    pub target: String,
}

/// Removes target text by replacing its PDF string operand with `()`.
pub fn remove_text_bytes(
    document: &Document,
    removal: &TextRemoval,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    replace_text_bytes(
        document,
        &TextReplacement {
            page: removal.page,
            target: removal.target.clone(),
            replacement: String::new(),
        },
    )
}

/// Visual cover rectangle for a text block (white or custom fill).
///
/// This appends an opaque filled rectangle over the target bbox; it does not
/// remove the underlying text operators from the content stream.
#[derive(Debug, Clone)]
pub struct TextBlockCover {
    /// Zero-based target page index.
    pub page: usize,
    /// Rectangle `[x0, y0, x1, y1]` in page user space.
    pub rect: [f64; 4],
    /// RGB fill components in 0..=1.
    pub color: [f64; 3],
}

/// Appends an opaque filled rectangle to visually cover a text block.
pub fn cover_text_block(
    document: &Document,
    cover: &TextBlockCover,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let [x0, y0, x1, y1] = cover.rect;
    if !cover.rect.iter().all(|value| value.is_finite())
        || x1 <= x0
        || y1 <= y0
        || !cover.color.iter().all(|value| value.is_finite())
    {
        return Err(WriteError::Invalid(
            "text block cover requires a finite rectangle and color".to_owned(),
        ));
    }
    let (_, _, mut page_dict) = page_for_edit(document, cover.page)?;
    let [red, green, blue] = cover.color;
    let mut content = Vec::new();
    content.extend_from_slice(b"q\n");
    content.extend_from_slice(
        format!(
            "{} {} {} rg\n",
            pdf_number(red),
            pdf_number(green),
            pdf_number(blue)
        )
        .as_bytes(),
    );
    content.extend_from_slice(
        format!(
            "{} {} {} {} re f\n",
            pdf_number(x0),
            pdf_number(y0),
            pdf_number(x1 - x0),
            pdf_number(y1 - y0)
        )
        .as_bytes(),
    );
    content.extend_from_slice(b"Q\n");
    let mut content_dict = Dict::new();
    content_dict.insert("Length", Object::Integer(content.len() as i64));
    let mut next_number = next_object_number(document);
    let content_number = allocate(&mut next_number);
    append_contents(document, &mut page_dict, content_number);
    let updates = vec![
        ObjectUpdate {
            number: content_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: content_dict,
                data: content,
            }),
        },
        ObjectUpdate {
            number: page_for_edit(document, cover.page)?.0.0,
            generation: 0,
            object: Object::Dict(page_dict),
        },
    ];
    let trailer = Dict::new();
    Ok((updates, trailer))
}

/// A raw 8-bit RGB image placed into a page rectangle.
#[derive(Debug, Clone)]
pub struct ImagePlacement {
    /// Zero-based target page index.
    pub page: usize,
    /// Target rectangle `[x0, y0, x1, y1]` in page user space.
    pub rect: [f64; 4],
    /// Source pixel width.
    pub width: usize,
    /// Source pixel height.
    pub height: usize,
    /// Row-major 8-bit RGB pixels, top row first.
    pub rgb: Vec<u8>,
}

/// Appends a Helvetica text block to a page's content streams.
pub fn add_text_block(
    document: &Document,
    block: &TextBlock,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if !block.position[0].is_finite()
        || !block.position[1].is_finite()
        || !block.size.is_finite()
        || block.size <= 0.0
    {
        return Err(WriteError::Invalid(
            "text block position/size must be finite and size positive".to_owned(),
        ));
    }
    if block.text.is_empty() || !block.text.bytes().all(|byte| (32..=126).contains(&byte)) {
        return Err(WriteError::Invalid(
            "text block supports non-empty ASCII printable text".to_owned(),
        ));
    }
    if block.color.iter().any(|value| !value.is_finite()) {
        return Err(WriteError::Invalid(
            "text block color must be finite".to_owned(),
        ));
    }
    let (reference, page, mut page_dict) = page_for_edit(document, block.page)?;
    let mut resources = page.resources.clone();
    let mut fonts = resources
        .get("Font")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let font_name = unique_resource_name(&fonts, "TxF");
    let mut next_number = next_object_number(document);
    let font_number = allocate(&mut next_number);
    let content_number = allocate(&mut next_number);
    fonts.insert(font_name.clone(), Object::Reference((font_number, 0)));
    resources.insert("Font", Object::Dict(fonts));

    let mut font_dict = Dict::new();
    font_dict.insert("Type", Object::Name("Font".to_owned()));
    font_dict.insert("Subtype", Object::Name("Type1".to_owned()));
    font_dict.insert("BaseFont", Object::Name("Helvetica".to_owned()));
    font_dict.insert("Encoding", Object::Name("WinAnsiEncoding".to_owned()));

    let [red, green, blue] = block.color;
    let text_literal = serialize_object(&Object::String(block.text.as_bytes().to_vec()));
    let mut content = Vec::new();
    content.extend_from_slice(b"q\nBT\n");
    content.extend_from_slice(format!("/{} {} Tf\n", font_name, pdf_number(block.size)).as_bytes());
    content.extend_from_slice(
        format!(
            "{} {} {} rg\n",
            pdf_number(red),
            pdf_number(green),
            pdf_number(blue)
        )
        .as_bytes(),
    );
    content.extend_from_slice(
        format!(
            "1 0 0 1 {} {} Tm\n",
            pdf_number(block.position[0]),
            pdf_number(block.position[1])
        )
        .as_bytes(),
    );
    content.extend_from_slice(&text_literal);
    content.extend_from_slice(b" Tj\nET\nQ\n");

    let mut content_dict = Dict::new();
    content_dict.insert("Length", Object::Integer(content.len() as i64));
    let content_number = append_contents(document, &mut page_dict, content_number);
    page_dict.insert("Resources", Object::Dict(resources));

    let updates = vec![
        ObjectUpdate {
            number: font_number,
            generation: 0,
            object: Object::Dict(font_dict),
        },
        ObjectUpdate {
            number: content_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: content_dict,
                data: content,
            }),
        },
        ObjectUpdate {
            number: reference.0,
            generation: reference.1,
            object: Object::Dict(page_dict),
        },
    ];
    Ok((updates, Dict::new()))
}

/// Grayscale (1 byte/pixel) image placement.
#[derive(Debug, Clone)]
pub struct GrayImagePlacement {
    /// Zero-based target page index.
    pub page: usize,
    /// Target rectangle `[x0, y0, x1, y1]` in page user space.
    pub rect: [f64; 4],
    /// Source pixel width.
    pub width: usize,
    /// Source pixel height.
    pub height: usize,
    /// Row-major 8-bit grayscale pixels, top row first.
    pub gray: Vec<u8>,
}

/// RGBA (4 bytes/pixel) image placement with an alpha soft mask.
#[derive(Debug, Clone)]
pub struct RgbaImagePlacement {
    /// Zero-based target page index.
    pub page: usize,
    /// Target rectangle `[x0, y0, x1, y1]` in page user space.
    pub rect: [f64; 4],
    /// Source pixel width.
    pub width: usize,
    /// Source pixel height.
    pub height: usize,
    /// Row-major 8-bit RGBA pixels, top row first.
    pub rgba: Vec<u8>,
}

/// JPEG (DCTDecode pass-through) image placement.
#[derive(Debug, Clone)]
pub struct JpegImagePlacement {
    /// Zero-based target page index.
    pub page: usize,
    /// Target rectangle `[x0, y0, x1, y1]` in page user space.
    pub rect: [f64; 4],
    /// Source pixel width.
    pub width: usize,
    /// Source pixel height.
    pub height: usize,
    /// Complete JPEG file bytes.
    pub jpeg: Vec<u8>,
}

fn insert_image_object(
    document: &Document,
    page_index: usize,
    rect: [f64; 4],
    base_dict: Dict,
    data: Vec<u8>,
    smask: Option<(Dict, Vec<u8>)>,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let [raw_x0, raw_y0, raw_x1, raw_y1] = rect;
    if [raw_x0, raw_y0, raw_x1, raw_y1]
        .iter()
        .any(|value| !value.is_finite())
    {
        return Err(WriteError::Invalid(
            "image rectangle must be finite".to_owned(),
        ));
    }
    let x0 = raw_x0.min(raw_x1);
    let y0 = raw_y0.min(raw_y1);
    let x1 = raw_x0.max(raw_x1);
    let y1 = raw_y0.max(raw_y1);
    if x1 <= x0 || y1 <= y0 {
        return Err(WriteError::Invalid(
            "image rectangle must have positive width and height".to_owned(),
        ));
    }
    let (reference, page, mut page_dict) = page_for_edit(document, page_index)?;
    let mut resources = page.resources.clone();
    let mut xobjects = resources
        .get("XObject")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let image_name = unique_resource_name(&xobjects, "Im");
    let mut next_number = next_object_number(document);
    let image_number = allocate(&mut next_number);
    let content_number = allocate(&mut next_number);
    xobjects.insert(image_name.clone(), Object::Reference((image_number, 0)));
    resources.insert("XObject", Object::Dict(xobjects));

    let mut image_dict = base_dict;
    image_dict.insert("Type", Object::Name("XObject".to_owned()));
    image_dict.insert("Subtype", Object::Name("Image".to_owned()));
    let mut updates = Vec::new();
    if let Some((mut mask_dict, mask_data)) = smask {
        let mask_number = allocate(&mut next_number);
        mask_dict.insert("Type", Object::Name("XObject".to_owned()));
        mask_dict.insert("Subtype", Object::Name("Image".to_owned()));
        mask_dict.insert("Length", Object::Integer(mask_data.len() as i64));
        image_dict.insert("SMask", Object::Reference((mask_number, 0)));
        updates.push(ObjectUpdate {
            number: mask_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: mask_dict,
                data: mask_data,
            }),
        });
    }
    image_dict.insert("Length", Object::Integer(data.len() as i64));

    let content = format!(
        "q\n{} 0 0 {} {} {} cm\n/{} Do\nQ\n",
        pdf_number(x1 - x0),
        pdf_number(y1 - y0),
        pdf_number(x0),
        pdf_number(y0),
        image_name
    )
    .into_bytes();
    let mut content_dict = Dict::new();
    content_dict.insert("Length", Object::Integer(content.len() as i64));
    let content_number = append_contents(document, &mut page_dict, content_number);
    page_dict.insert("Resources", Object::Dict(resources));

    updates.push(ObjectUpdate {
        number: image_number,
        generation: 0,
        object: Object::Stream(Stream {
            dict: image_dict,
            data,
        }),
    });
    updates.push(ObjectUpdate {
        number: content_number,
        generation: 0,
        object: Object::Stream(Stream {
            dict: content_dict,
            data: content,
        }),
    });
    updates.push(ObjectUpdate {
        number: reference.0,
        generation: reference.1,
        object: Object::Dict(page_dict),
    });
    Ok((updates, Dict::new()))
}

/// Embeds a grayscale (8-bit) image XObject.
pub fn insert_image_gray(
    document: &Document,
    placement: &GrayImagePlacement,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if placement.width == 0
        || placement.height == 0
        || placement.gray.len() != placement.width.saturating_mul(placement.height)
    {
        return Err(WriteError::Invalid(
            "grayscale image dimensions must be non-zero and match byte length".to_owned(),
        ));
    }
    let mut dict = Dict::new();
    dict.insert("Width", Object::Integer(placement.width as i64));
    dict.insert("Height", Object::Integer(placement.height as i64));
    dict.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
    dict.insert("BitsPerComponent", Object::Integer(8));
    insert_image_object(
        document,
        placement.page,
        placement.rect,
        dict,
        placement.gray.clone(),
        None,
    )
}

/// Embeds an RGBA image with its alpha channel as an SMask.
pub fn insert_image_rgba(
    document: &Document,
    placement: &RgbaImagePlacement,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let pixels = placement.width.saturating_mul(placement.height);
    if placement.width == 0 || placement.height == 0 || placement.rgba.len() != pixels * 4 {
        return Err(WriteError::Invalid(
            "RGBA image dimensions must be non-zero and match byte length".to_owned(),
        ));
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    let mut alpha = Vec::with_capacity(pixels);
    for pixel in placement.rgba.chunks_exact(4) {
        rgb.extend_from_slice(&pixel[..3]);
        alpha.push(pixel[3]);
    }
    let mut dict = Dict::new();
    dict.insert("Width", Object::Integer(placement.width as i64));
    dict.insert("Height", Object::Integer(placement.height as i64));
    dict.insert("ColorSpace", Object::Name("DeviceRGB".to_owned()));
    dict.insert("BitsPerComponent", Object::Integer(8));
    let mut mask = Dict::new();
    mask.insert("Width", Object::Integer(placement.width as i64));
    mask.insert("Height", Object::Integer(placement.height as i64));
    mask.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
    mask.insert("BitsPerComponent", Object::Integer(8));
    insert_image_object(
        document,
        placement.page,
        placement.rect,
        dict,
        rgb,
        Some((mask, alpha)),
    )
}

/// Embeds a JPEG image as a DCTDecode XObject.
pub fn insert_image_jpeg(
    document: &Document,
    placement: &JpegImagePlacement,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if placement.width == 0 || placement.height == 0 || placement.jpeg.len() < 4 {
        return Err(WriteError::Invalid(
            "JPEG image needs non-zero dimensions and JPEG bytes".to_owned(),
        ));
    }
    let mut dict = Dict::new();
    dict.insert("Width", Object::Integer(placement.width as i64));
    dict.insert("Height", Object::Integer(placement.height as i64));
    dict.insert("ColorSpace", Object::Name("DeviceRGB".to_owned()));
    dict.insert("BitsPerComponent", Object::Integer(8));
    dict.insert("Filter", Object::Name("DCTDecode".to_owned()));
    insert_image_object(
        document,
        placement.page,
        placement.rect,
        dict,
        placement.jpeg.clone(),
        None,
    )
}

/// Adds a text block using UTF-8 text and an embedded TrueType font (W-17).
///
/// Builds a `Type0 / Identity-H` font with a subset `FontFile2`, a ToUnicode
/// CMap and a `CIDFontType2` descendant; the text is encoded as 2-byte glyph
/// IDs so CJK and Latin text round-trip through `pagella text`.
pub fn add_text_block_utf8(
    document: &Document,
    block: &TextBlock,
    font_data: &[u8],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if !block.position[0].is_finite()
        || !block.position[1].is_finite()
        || !block.size.is_finite()
        || block.size <= 0.0
    {
        return Err(WriteError::Invalid(
            "text block position/size must be finite and size positive".to_owned(),
        ));
    }
    if block.text.is_empty() {
        return Err(WriteError::Invalid(
            "text block text must not be empty".to_owned(),
        ));
    }
    if block.color.iter().any(|value| !value.is_finite()) {
        return Err(WriteError::Invalid(
            "text block color must be finite".to_owned(),
        ));
    }
    // Build a synthetic IR document so prepare_embedded_font collects exactly
    // the glyphs used by this text block.
    let ir_page = pagella_ir::Page {
        width: 595.0,
        height: 842.0,
        blocks: vec![pagella_ir::Block {
            bbox: pagella_ir::Rect::new(0.0, 0.0, 595.0, 14.0),
            kind: pagella_ir::BlockKind::Text(block.text.clone()),
            lines: Vec::new(),
            reading_order: 0,
        }],
        reading_order: vec![0],
    };
    let ir_doc = pagella_ir::Document {
        pages: vec![ir_page],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Unknown,
        losses: pagella_ir::source::ConversionLoss::default(),
    };
    let embedded = crate::embed_font::prepare_embedded_font(&ir_doc, font_data)?;
    let tounicode = crate::from_ir::build_tounicode(&embedded);

    let (reference, page, mut page_dict) = page_for_edit(document, block.page)?;
    let mut resources = page.resources.clone();
    let mut fonts = resources
        .get("Font")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let font_name = unique_resource_name(&fonts, "TxU");
    let mut next_number = next_object_number(document);
    let type0_number = allocate(&mut next_number);
    let cid_number = allocate(&mut next_number);
    let descriptor_number = allocate(&mut next_number);
    let fontfile_number = allocate(&mut next_number);
    let tounicode_number = allocate(&mut next_number);
    let content_number = allocate(&mut next_number);

    fonts.insert(font_name.clone(), Object::Reference((type0_number, 0)));
    resources.insert("Font", Object::Dict(fonts));

    let mut type0 = Dict::new();
    type0.insert("Type", Object::Name("Font".to_owned()));
    type0.insert("Subtype", Object::Name("Type0".to_owned()));
    type0.insert("BaseFont", Object::Name("PagellaEdit".to_owned()));
    type0.insert("Encoding", Object::Name("Identity-H".to_owned()));
    type0.insert(
        "DescendantFonts",
        Object::Array(vec![Object::Reference((cid_number, 0))]),
    );
    type0.insert("ToUnicode", Object::Reference((tounicode_number, 0)));

    let mut width_array = Vec::new();
    for (gid, width) in &embedded.widths {
        width_array.push(Object::Integer(i64::from(*gid)));
        width_array.push(Object::Array(vec![Object::Real(*width)]));
    }
    let mut cid = Dict::new();
    cid.insert("Type", Object::Name("Font".to_owned()));
    cid.insert("Subtype", Object::Name("CIDFontType2".to_owned()));
    cid.insert("BaseFont", Object::Name("PagellaEdit".to_owned()));
    let mut system_info = Dict::new();
    system_info.insert("Registry", Object::String(b"Adobe".to_vec()));
    system_info.insert("Ordering", Object::String(b"Identity".to_vec()));
    system_info.insert("Supplement", Object::Integer(0));
    cid.insert("CIDSystemInfo", Object::Dict(system_info));
    cid.insert("FontDescriptor", Object::Reference((descriptor_number, 0)));
    cid.insert("DW", Object::Integer(1000));
    cid.insert("W", Object::Array(width_array));

    let mut descriptor = Dict::new();
    descriptor.insert("Type", Object::Name("FontDescriptor".to_owned()));
    descriptor.insert("FontName", Object::Name("PagellaEdit".to_owned()));
    descriptor.insert("Flags", Object::Integer(32));
    descriptor.insert(
        "FontBBox",
        Object::Array(
            embedded
                .bbox
                .iter()
                .map(|value| Object::Integer(i64::from(*value)))
                .collect(),
        ),
    );
    descriptor.insert("ItalicAngle", Object::Integer(0));
    descriptor.insert("Ascent", Object::Integer(i64::from(embedded.ascent)));
    descriptor.insert("Descent", Object::Integer(i64::from(embedded.descent)));
    descriptor.insert("CapHeight", Object::Integer(i64::from(embedded.cap_height)));
    descriptor.insert("StemV", Object::Integer(80));
    descriptor.insert("FontFile2", Object::Reference((fontfile_number, 0)));

    let mut fontfile_dict = Dict::new();
    fontfile_dict.insert("Length", Object::Integer(embedded.subset.len() as i64));
    fontfile_dict.insert("Length1", Object::Integer(embedded.subset.len() as i64));

    let mut tounicode_dict = Dict::new();
    tounicode_dict.insert("Length", Object::Integer(tounicode.len() as i64));

    let mut hex = String::new();
    for ch in block.text.chars() {
        let gid = embedded.glyphs.get(&ch).copied().unwrap_or(0);
        hex.push_str(&format!("{gid:04X}"));
    }
    let [red, green, blue] = block.color;
    let content = format!(
        "q\nBT\n/{} {} Tf\n{} {} {} rg\n1 0 0 1 {} {} Tm\n<{hex}> Tj\nET\nQ\n",
        font_name,
        pdf_number(block.size),
        pdf_number(red),
        pdf_number(green),
        pdf_number(blue),
        pdf_number(block.position[0]),
        pdf_number(block.position[1])
    )
    .into_bytes();
    let mut content_dict = Dict::new();
    content_dict.insert("Length", Object::Integer(content.len() as i64));
    let content_number = append_contents(document, &mut page_dict, content_number);
    page_dict.insert("Resources", Object::Dict(resources));
    let updates = vec![
        ObjectUpdate {
            number: type0_number,
            generation: 0,
            object: Object::Dict(type0),
        },
        ObjectUpdate {
            number: cid_number,
            generation: 0,
            object: Object::Dict(cid),
        },
        ObjectUpdate {
            number: descriptor_number,
            generation: 0,
            object: Object::Dict(descriptor),
        },
        ObjectUpdate {
            number: fontfile_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: fontfile_dict,
                data: embedded.subset,
            }),
        },
        ObjectUpdate {
            number: tounicode_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: tounicode_dict,
                data: tounicode.into_bytes(),
            }),
        },
        ObjectUpdate {
            number: content_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: content_dict,
                data: content,
            }),
        },
        ObjectUpdate {
            number: reference.0,
            generation: reference.1,
            object: Object::Dict(page_dict),
        },
    ];
    Ok((updates, Dict::new()))
}

/// Embeds a raw RGB image XObject and paints it into `placement.rect`.
pub fn insert_image(
    document: &Document,
    placement: &ImagePlacement,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if placement.width == 0
        || placement.height == 0
        || placement.rgb.len()
            != placement
                .width
                .saturating_mul(placement.height)
                .saturating_mul(3)
    {
        return Err(WriteError::Invalid(
            "image dimensions must be non-zero and match RGB byte length".to_owned(),
        ));
    }
    let [raw_x0, raw_y0, raw_x1, raw_y1] = placement.rect;
    if [raw_x0, raw_y0, raw_x1, raw_y1]
        .iter()
        .any(|value| !value.is_finite())
    {
        return Err(WriteError::Invalid(
            "image rectangle must be finite".to_owned(),
        ));
    }
    let x0 = raw_x0.min(raw_x1);
    let y0 = raw_y0.min(raw_y1);
    let x1 = raw_x0.max(raw_x1);
    let y1 = raw_y0.max(raw_y1);
    if x1 <= x0 || y1 <= y0 {
        return Err(WriteError::Invalid(
            "image rectangle must have positive width and height".to_owned(),
        ));
    }
    let (reference, page, mut page_dict) = page_for_edit(document, placement.page)?;
    let mut resources = page.resources.clone();
    let mut xobjects = resources
        .get("XObject")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let image_name = unique_resource_name(&xobjects, "Im");
    let mut next_number = next_object_number(document);
    let image_number = allocate(&mut next_number);
    let content_number = allocate(&mut next_number);
    xobjects.insert(image_name.clone(), Object::Reference((image_number, 0)));
    resources.insert("XObject", Object::Dict(xobjects));

    let mut image_dict = Dict::new();
    image_dict.insert("Type", Object::Name("XObject".to_owned()));
    image_dict.insert("Subtype", Object::Name("Image".to_owned()));
    image_dict.insert("Width", Object::Integer(placement.width as i64));
    image_dict.insert("Height", Object::Integer(placement.height as i64));
    image_dict.insert("ColorSpace", Object::Name("DeviceRGB".to_owned()));
    image_dict.insert("BitsPerComponent", Object::Integer(8));

    let content = format!(
        "q\n{} 0 0 {} {} {} cm\n/{} Do\nQ\n",
        pdf_number(x1 - x0),
        pdf_number(y1 - y0),
        pdf_number(x0),
        pdf_number(y0),
        image_name
    )
    .into_bytes();
    let mut content_dict = Dict::new();
    content_dict.insert("Length", Object::Integer(content.len() as i64));
    let content_number = append_contents(document, &mut page_dict, content_number);
    page_dict.insert("Resources", Object::Dict(resources));

    let updates = vec![
        ObjectUpdate {
            number: image_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: image_dict,
                data: placement.rgb.clone(),
            }),
        },
        ObjectUpdate {
            number: content_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: content_dict,
                data: content,
            }),
        },
        ObjectUpdate {
            number: reference.0,
            generation: reference.1,
            object: Object::Dict(page_dict),
        },
    ];
    Ok((updates, Dict::new()))
}

fn page_for_edit(
    document: &Document,
    page_index: usize,
) -> Result<(ObjRef, pagella_pdf::Page, Dict), WriteError> {
    let pages = document
        .pages_with_refs()
        .map_err(|error| WriteError::Invalid(error.to_string()))?;
    let Some((reference, page)) = pages.get(page_index) else {
        return Err(WriteError::Invalid(format!(
            "page index {} is out of range (1..={})",
            page_index + 1,
            pages.len()
        )));
    };
    let Some(reference) = reference else {
        return Err(WriteError::Invalid(format!(
            "page {} has no indirect object reference",
            page_index + 1
        )));
    };
    let dict = document
        .get_object(reference.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("page is not a dictionary".to_owned()))?;
    Ok((*reference, page.clone(), dict))
}

fn append_contents(document: &Document, page: &mut Dict, content_number: u32) -> u32 {
    let new_ref = Object::Reference((content_number, 0));
    let contents = match page.get("Contents").cloned() {
        None => new_ref,
        Some(existing) => match document.resolve(&existing) {
            Object::Array(mut items) => {
                items.push(new_ref);
                Object::Array(items)
            }
            _ => Object::Array(vec![existing, new_ref]),
        },
    };
    page.insert("Contents", contents);
    content_number
}

fn allocate(next_number: &mut u32) -> u32 {
    let number = *next_number;
    *next_number = next_number.saturating_add(1);
    number
}

fn unique_resource_name(existing: &Dict, prefix: &str) -> String {
    for index in 1.. {
        let candidate = format!("{prefix}{index}");
        if existing.get(&candidate).is_none() {
            return candidate;
        }
    }
    unreachable!()
}

fn pdf_number(value: f64) -> String {
    let mut text = format!("{value:.6}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" { "0".to_owned() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn adds_text_block_and_extracts_it() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let (updates, trailer) = add_text_block(
            &document,
            &TextBlock {
                page: 0,
                position: [10.0, 20.0],
                size: 12.0,
                text: "Hello".to_owned(),
                color: [1.0, 0.0, 0.0],
            },
        )
        .expect("add text block");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let pages = reopened.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&reopened, &pages[0], 0)
                .expect("extract");
        assert_eq!(extracted.spans.len(), 1);
        let span = &extracted.spans[0];
        assert_eq!(span.text, "Hello");
        assert_eq!(span.font_size, 12.0);
        assert_eq!(span.baseline, [10.0, 20.0]);
        assert_eq!(
            span.fill_color,
            pagella_pdf::geom::Color::Rgb(1.0, 0.0, 0.0)
        );
        assert!(
            add_text_block(
                &reopened,
                &TextBlock {
                    page: 0,
                    position: [0.0, 0.0],
                    size: 12.0,
                    text: "中文".to_owned(),
                    color: [0.0, 0.0, 0.0],
                }
            )
            .is_err()
        );
        assert!(
            add_text_block(
                &reopened,
                &TextBlock {
                    page: 9,
                    position: [0.0, 0.0],
                    size: 12.0,
                    text: "x".to_owned(),
                    color: [0.0, 0.0, 0.0],
                }
            )
            .is_err()
        );
    }

    #[test]
    fn embeds_rgb_image_xobject_and_content_reference() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let rgb = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let (updates, trailer) = insert_image(
            &document,
            &ImagePlacement {
                page: 0,
                rect: [10.0, 10.0, 30.0, 30.0],
                width: 2,
                height: 2,
                rgb: rgb.clone(),
            },
        )
        .expect("insert image");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let pages = reopened.pages().expect("pages");
        let page = &pages[0];
        let xobjects = page
            .resources
            .get("XObject")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .expect("XObject resources");
        let image_ref = xobjects.get("Im1").cloned().expect("Im1 resource present");
        let Object::Stream(image) = reopened.resolve(&image_ref) else {
            panic!("image resource should be a stream");
        };
        assert_eq!(image.dict.get_int("Width"), Some(2));
        assert_eq!(image.dict.get_int("Height"), Some(2));
        assert_eq!(image.dict.get_name("ColorSpace"), Some("DeviceRGB"));
        assert_eq!(image.data, rgb);
        let content_bytes = page.contents.concat();
        let content = String::from_utf8_lossy(&content_bytes);
        assert!(content.contains("/Im1 Do"), "{content}");
        assert!(content.contains("20 0 0 20 10 10 cm"), "{content}");
        assert!(
            insert_image(
                &reopened,
                &ImagePlacement {
                    page: 0,
                    rect: [0.0, 0.0, 0.0, 10.0],
                    width: 2,
                    height: 2,
                    rgb: vec![0; 12],
                }
            )
            .is_err()
        );
        assert!(
            insert_image(
                &reopened,
                &ImagePlacement {
                    page: 0,
                    rect: [0.0, 0.0, 10.0, 10.0],
                    width: 2,
                    height: 2,
                    rgb: vec![0; 3],
                }
            )
            .is_err()
        );
    }

    #[test]
    fn covers_text_block_with_opaque_rectangle() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let (updates, _) = cover_text_block(
            &document,
            &TextBlockCover {
                page: 0,
                rect: [10.0, 20.0, 80.0, 40.0],
                color: [1.0, 1.0, 1.0],
            },
        )
        .expect("cover text block");
        assert!(updates.iter().any(|update| matches!(
            &update.object,
            Object::Stream(stream) if String::from_utf8_lossy(&stream.data).contains("70 20 re f")
        )));
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        assert!(!reopened.pages().expect("pages").is_empty());
        assert!(
            cover_text_block(
                &document,
                &TextBlockCover {
                    page: 0,
                    rect: [80.0, 20.0, 10.0, 40.0],
                    color: [1.0, 1.0, 1.0],
                }
            )
            .is_err()
        );
    }

    #[test]
    fn replaces_text_bytes_in_simple_content_stream() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let (add_updates, trailer) = add_text_block(
            &document,
            &TextBlock {
                page: 0,
                position: [10.0, 20.0],
                size: 12.0,
                text: "Hello".to_owned(),
                color: [0.0, 0.0, 0.0],
            },
        )
        .expect("add text");
        let initial = crate::incremental_save(&document, &add_updates, &trailer).expect("save");
        let reopened = Document::open(initial).expect("reopen");
        let (updates, _) = replace_text_bytes(
            &reopened,
            &TextReplacement {
                page: 0,
                target: "Hello".to_owned(),
                replacement: "World".to_owned(),
            },
        )
        .expect("replace text");
        let saved =
            crate::incremental_save(&reopened, &updates, &Dict::new()).expect("save replacement");
        let final_doc = Document::open(saved).expect("reopen replacement");
        let pages = final_doc.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&final_doc, &pages[0], 0)
                .expect("extract");
        assert!(extracted.spans.iter().any(|span| span.text == "World"));
        assert!(!extracted.spans.iter().any(|span| span.text == "Hello"));
        assert!(
            replace_text_bytes(
                &final_doc,
                &TextReplacement {
                    page: 0,
                    target: "missing".to_owned(),
                    replacement: "x".to_owned(),
                }
            )
            .is_err()
        );
    }

    #[test]
    fn estimates_text_replacement_overflow() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let (add_updates, trailer) = add_text_block(
            &document,
            &TextBlock {
                page: 0,
                position: [10.0, 20.0],
                size: 12.0,
                text: "Hello".to_owned(),
                color: [0.0, 0.0, 0.0],
            },
        )
        .expect("add text");
        let pdf = crate::incremental_save(&document, &add_updates, &trailer).expect("save");
        let reopened = Document::open(pdf).expect("reopen");
        let short = estimate_text_replacement_fit(
            &reopened,
            &TextReplacement {
                page: 0,
                target: "Hello".to_owned(),
                replacement: "World".to_owned(),
            },
        )
        .expect("estimate short");
        assert!(!short.overflow);
        assert!(short.target_width > 0.0);
        let long = estimate_text_replacement_fit(
            &reopened,
            &TextReplacement {
                page: 0,
                target: "Hello".to_owned(),
                replacement: "W".repeat(100),
            },
        )
        .expect("estimate long");
        assert!(long.overflow);
        assert!(long.predicted_width > long.target_width);
    }

    #[test]
    fn removes_text_bytes_from_simple_content_stream() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let (add_updates, trailer) = add_text_block(
            &document,
            &TextBlock {
                page: 0,
                position: [10.0, 20.0],
                size: 12.0,
                text: "Delete me".to_owned(),
                color: [0.0, 0.0, 0.0],
            },
        )
        .expect("add text");
        let initial = crate::incremental_save(&document, &add_updates, &trailer).expect("save");
        let reopened = Document::open(initial).expect("reopen");
        let (updates, _) = remove_text_bytes(
            &reopened,
            &TextRemoval {
                page: 0,
                target: "Delete me".to_owned(),
            },
        )
        .expect("remove text");
        let saved =
            crate::incremental_save(&reopened, &updates, &Dict::new()).expect("save removal");
        let final_doc = Document::open(saved).expect("reopen removal");
        let pages = final_doc.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&final_doc, &pages[0], 0)
                .expect("extract");
        assert!(extracted.spans.iter().all(|span| span.text != "Delete me"));
    }

    #[test]
    fn reflows_long_replacement_into_multiple_lines() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let (updates, trailer) = add_text_block(
            &document,
            &TextBlock {
                page: 0,
                position: [10.0, 80.0],
                size: 12.0,
                text: "Hello".to_owned(),
                color: [0.0, 0.0, 0.0],
            },
        )
        .expect("add text");
        let with_text =
            crate::incremental_save(&document, &updates, &trailer).expect("save initial");
        let reopened = Document::open(with_text).expect("reopen");
        let replacement_text = "Hello wonderful world of reflowed text blocks";
        let (bytes, lines) = reflow_text_replacement(
            &reopened,
            &TextReplacement {
                page: 0,
                target: "Hello".to_owned(),
                replacement: replacement_text.to_owned(),
            },
            1.2,
        )
        .expect("reflow");
        assert!(lines >= 2, "expected multi-line reflow, got {lines} lines");
        let final_doc = Document::open(bytes).expect("reopen reflow");
        let pages = final_doc.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&final_doc, &pages[0], 0)
                .expect("extract");
        let joined: String = extracted
            .spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join("");
        assert_eq!(joined.replace(' ', ""), replacement_text.replace(' ', ""));
        assert!(extracted.spans.len() >= 2);
    }

    #[test]
    fn adds_utf8_text_block_with_embedded_font() {
        let font = include_bytes!("../../../assets/fonts/PagellaSelfhosted.ttf");
        let document = Document::open(sample_pdf()).expect("open sample");
        let (updates, trailer) = add_text_block_utf8(
            &document,
            &TextBlock {
                page: 0,
                position: [72.0, 100.0],
                size: 16.0,
                text: "中文排版".to_owned(),
                color: [0.0, 0.0, 0.0],
            },
            font,
        )
        .expect("add utf8 text");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let pages = reopened.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&reopened, &pages[0], 0)
                .expect("extract");
        let text: String = extracted.spans.iter().map(|s| s.text.clone()).collect();
        assert_eq!(text, "中文排版");
    }
    #[test]
    fn inserts_gray_rgba_and_jpeg_images() {
        let document = Document::open(sample_pdf()).expect("open sample");
        // Grayscale.
        let (updates, trailer) = insert_image_gray(
            &document,
            &GrayImagePlacement {
                page: 0,
                rect: [10.0, 10.0, 60.0, 60.0],
                width: 4,
                height: 4,
                gray: vec![128; 16],
            },
        )
        .expect("gray image");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save gray");
        let text = String::from_utf8_lossy(&saved);
        assert!(text.contains("/DeviceGray"), "gray colorspace missing");
        assert!(text.contains("/Subtype /Image"));
        // RGBA with SMask.
        let (updates, trailer) = insert_image_rgba(
            &document,
            &RgbaImagePlacement {
                page: 0,
                rect: [20.0, 20.0, 80.0, 80.0],
                width: 2,
                height: 2,
                rgba: vec![
                    255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 0, 255, 255, 255, 255,
                ],
            },
        )
        .expect("rgba image");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save rgba");
        let text = String::from_utf8_lossy(&saved);
        assert!(text.contains("/SMask"), "RGBA alpha SMask missing");
        // JPEG DCTDecode.
        let (updates, trailer) = insert_image_jpeg(
            &document,
            &JpegImagePlacement {
                page: 0,
                rect: [0.0, 0.0, 40.0, 40.0],
                width: 2,
                height: 2,
                jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
            },
        )
        .expect("jpeg image");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save jpeg");
        let text = String::from_utf8_lossy(&saved);
        assert!(text.contains("/DCTDecode"), "JPEG DCTDecode filter missing");
    }
}

#[cfg(test)]
mod filtered_stream_tests {
    use super::*;

    fn flate_pdf() -> Vec<u8> {
        let content = b"BT /F1 12 Tf 10 70 Td (Hello) Tj ET";
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(content, 6);
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let texts = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
        ];
        for (index, body) in texts.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        // object 4: compressed content stream (raw bytes)
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
                compressed.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn replaces_text_in_flate_filtered_stream() {
        let document = Document::open(flate_pdf()).expect("open");
        let (updates, _) = replace_text_bytes(
            &document,
            &TextReplacement {
                page: 0,
                target: "Hello".to_owned(),
                replacement: "World".to_owned(),
            },
        )
        .expect("filtered replace");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let pages = reopened.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&reopened, &pages[0], 0)
                .expect("extract");
        assert!(extracted.spans.iter().any(|span| span.text == "World"));
    }
    fn inline_image_pdf() -> Vec<u8> {
        let content = b"q BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x01\x02\x03 EI Q BT /F1 12 Tf 10 70 Td (Hello) Tj ET";
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let texts = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
        ];
        for (index, body) in texts.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        pdf.extend_from_slice(content);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn preserves_inline_image_bytes_during_text_replacement() {
        let document = Document::open(inline_image_pdf()).expect("open");
        let (updates, _) = replace_text_bytes(
            &document,
            &TextReplacement {
                page: 0,
                target: "Hello".to_owned(),
                replacement: "World".to_owned(),
            },
        )
        .expect("replace with inline image");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let pages = reopened.pages().expect("pages");
        let stream = reopened
            .decode_stream_object(&pages[0].dict.get("Contents").expect("contents").clone())
            .expect("decode");
        assert!(
            stream.windows(4).any(|w| w == [0, 1, 2, 3]),
            "inline image bytes lost"
        );
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&reopened, &pages[0], 0)
                .expect("extract");
        assert!(extracted.spans.iter().any(|s| s.text == "World"));
    }
}
