//! The `pagella` command-line binary.

#![forbid(unsafe_code)]

mod error;
mod help;
mod sbom;
mod serve;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use error::{CliError, EXIT_SUCCESS, EXIT_VALIDATION};
use help::{command_help, find_command, top_level_help};

/// True source of the version number: the workspace package version.
const VERSION: &str = env!("CARGO_PKG_VERSION");

enum OutputMode {
    Human,
    Json,
    Pretty,
}

fn json_page(value: Option<&serde_json::Value>, label: &str) -> Result<usize, CliError> {
    let page = value
        .and_then(|value| value.as_u64())
        .and_then(|value| usize::try_from(value).ok())
        .filter(|page| *page >= 1)
        .ok_or_else(|| CliError::Usage(format!("`{label}` must be a 1-based page number")))?;
    Ok(page - 1)
}

fn json_numbers<const N: usize>(
    value: Option<&serde_json::Value>,
    label: &str,
) -> Result<[f64; N], CliError> {
    let items = value
        .and_then(|value| value.as_array())
        .ok_or_else(|| CliError::Usage(format!("`{label}` must be an array of {N} numbers")))?;
    if items.len() != N {
        return Err(CliError::Usage(format!(
            "`{label}` must contain exactly {N} numbers"
        )));
    }
    let mut numbers = [0.0; N];
    for (slot, item) in numbers.iter_mut().zip(items) {
        *slot = item
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| CliError::Usage(format!("`{label}` must contain finite numbers")))?;
    }
    Ok(numbers)
}

fn parse_jpeg_quality(value: &str) -> Result<u8, CliError> {
    let quality: u8 = value
        .parse()
        .map_err(|_| CliError::Usage(format!("invalid `--quality` value `{value}`")))?;
    if !(1..=100).contains(&quality) {
        return Err(CliError::Usage(
            "`--quality` must be between 1 and 100".to_owned(),
        ));
    }
    Ok(quality)
}

fn option_value(args: &[String], index: usize, option: &str) -> Result<String, CliError> {
    args.get(index + 1)
        .cloned()
        .ok_or_else(|| CliError::Usage(format!("option `{option}` requires a value")))
}

fn run_render(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut dpi: f64 = 150.0;
    let mut page_filter: Option<usize> = None;
    let mut password: Option<String> = None;
    let mut output_format = "png".to_owned();
    let mut jpeg_quality: u8 = 85;
    let mut halftone: Option<(f64, f64)> = None;
    let mut index = 0usize;

    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--format" => {
                let value = option_value(args, index, arg)?;
                if value != "png" && value != "jpeg" && value != "raw" && value != "cmyk" {
                    return Err(CliError::Usage(format!(
                        "invalid `--format` value `{value}` (expected png, jpeg, raw, or cmyk)"
                    )));
                }
                output_format = value;
                index += 2;
            }
            other if other.starts_with("--format=") => {
                let value = &other["--format=".len()..];
                if value != "png" && value != "jpeg" && value != "raw" && value != "cmyk" {
                    return Err(CliError::Usage(format!(
                        "invalid `--format` value `{value}` (expected png, jpeg, raw, or cmyk)"
                    )));
                }
                output_format = value.to_owned();
                index += 1;
            }
            "--halftone" => {
                let value = option_value(args, index, arg)?;
                let cell: f64 = value.split(',').next().unwrap_or("").parse().map_err(|_| {
                    CliError::Usage(format!("invalid `--halftone` value `{value}`"))
                })?;
                let angle: f64 = value
                    .split(',')
                    .nth(1)
                    .unwrap_or("45")
                    .parse()
                    .map_err(|_| {
                        CliError::Usage(format!("invalid `--halftone` value `{value}`"))
                    })?;
                halftone = Some((cell, angle));
                index += 2;
            }
            "--quality" => {
                let value = option_value(args, index, arg)?;
                jpeg_quality = parse_jpeg_quality(&value)?;
                index += 2;
            }
            other if other.starts_with("--quality=") => {
                jpeg_quality = parse_jpeg_quality(&other["--quality=".len()..])?;
                index += 1;
            }
            "--dpi" => {
                let value = option_value(args, index, arg)?;
                dpi = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid `--dpi` value `{value}`")))?;
                index += 2;
            }
            "--page" => {
                let value = option_value(args, index, arg)?;
                let page: usize = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid `--page` value `{value}`")))?;
                if page == 0 {
                    return Err(CliError::Usage("`--page` is 1-based".to_owned()));
                }
                page_filter = Some(page);
                index += 2;
            }
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--dpi=") => {
                let value = &other["--dpi=".len()..];
                dpi = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid `--dpi` value `{value}`")))?;
                index += 1;
            }
            other if other.starts_with("--page=") => {
                let value = &other["--page=".len()..];
                let page: usize = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid `--page` value `{value}`")))?;
                if page == 0 {
                    return Err(CliError::Usage("`--page` is 1-based".to_owned()));
                }
                page_filter = Some(page);
                index += 1;
            }
            other if other.starts_with("-o=") => {
                output = Some(other["-o=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `render`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`render` accepts exactly one input file".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }

    let input =
        input.ok_or_else(|| CliError::Usage("`render` requires an input PDF path".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`render` requires `-o <out-dir>`".to_owned()))?;

    let bytes = fs::read(&input)
        .map_err(|error| CliError::Runtime(format!("cannot read `{input}`: {error}")))?;
    let document = match pagella_pdf::Document::open_with_password(bytes, password.as_deref()) {
        Ok(document) => document,
        Err(pagella_pdf::PdfError::InvalidPassword) => {
            return Err(CliError::Runtime(
                "pagella.crypto: bad password (incorrect PDF password or unsupported encryption)"
                    .to_owned(),
            ));
        }
        Err(pagella_pdf::PdfError::Encrypted) => {
            return Err(CliError::Runtime(
                "PDF is encrypted: pass `--password <password>`".to_owned(),
            ));
        }
        Err(error) => return Err(CliError::Runtime(format!("cannot parse PDF: {error}"))),
    };

    let pages = document
        .pages()
        .map_err(|error| CliError::Runtime(format!("cannot read page tree: {error}")))?;
    if let Some(page) = page_filter {
        if page > pages.len() {
            return Err(CliError::Usage(format!(
                "page {page} is out of range (document has {} page(s))",
                pages.len()
            )));
        }
    }

    let out_dir = Path::new(&output);
    fs::create_dir_all(out_dir).map_err(|error| {
        CliError::Runtime(format!(
            "cannot create output directory `{output}`: {error}"
        ))
    })?;

    let mut rendered = 0usize;
    for page in &pages {
        let number = page.index + 1;
        if page_filter.is_some_and(|selected| selected != number) {
            continue;
        }
        let render_start = std::time::Instant::now();
        let image = pagella_render::render_page(&document, page, dpi)
            .map_err(|error| CliError::Runtime(format!("page {number}: {error}")))?;
        if std::env::var_os("PAGELLA_PROFILE").is_some() {
            eprintln!(
                "profile total_render={:.1}ms",
                render_start.elapsed().as_secs_f64() * 1000.0
            );
        }
        let encode_start = std::time::Instant::now();
        let mut rgb = image.rgb.clone();
        if let Some((cell, angle)) = halftone {
            pagella_render::cmyk::halftone_rgb(&mut rgb, image.width, image.height, cell, angle);
        }
        let (path, encoded): (PathBuf, Vec<u8>) = match output_format.as_str() {
            "raw" => (out_dir.join(format!("page-{number:04}.rgb")), rgb.clone()),
            "cmyk" => (
                out_dir.join(format!("page-{number:04}.cmyk")),
                pagella_render::cmyk::rgb_to_cmyk(&rgb),
            ),
            "jpeg" => (
                out_dir.join(format!("page-{number:04}.jpg")),
                pagella_render::jpeg::encode_rgb(image.width, image.height, &rgb, jpeg_quality),
            ),
            _ => (
                out_dir.join(format!("page-{number:04}.png")),
                pagella_render::png::encode_rgb(image.width, image.height, &rgb),
            ),
        };
        if std::env::var_os("PAGELLA_PROFILE").is_some() {
            let label = match output_format.as_str() {
                "raw" => "raw_copy",
                "jpeg" => "jpeg_encode",
                _ => "png_encode",
            };
            eprintln!(
                "profile {label}={:.1}ms",
                encode_start.elapsed().as_secs_f64() * 1000.0
            );
        }
        fs::write(&path, encoded).map_err(|error| {
            CliError::Runtime(format!("cannot write `{}`: {error}", path.display()))
        })?;
        println!(
            "{} ({}x{}, {dpi} dpi)",
            path.display(),
            image.width,
            image.height
        );
        rendered += 1;
    }
    if rendered == 0 {
        return Err(CliError::Runtime(
            "document has no pages to render".to_owned(),
        ));
    }
    Ok(EXIT_SUCCESS)
}

fn run_text(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut page_filter: Option<usize> = None;
    let mut password: Option<String> = None;
    let mut json_output = false;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--page" => {
                let value = option_value(args, index, arg)?;
                let page: usize = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid `--page` value `{value}`")))?;
                if page == 0 {
                    return Err(CliError::Usage("`--page` is 1-based".to_owned()));
                }
                page_filter = Some(page);
                index += 2;
            }
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--json" => {
                json_output = true;
                index += 1;
            }
            other if other.starts_with("--page=") => {
                let value = &other["--page=".len()..];
                let page: usize = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid `--page` value `{value}`")))?;
                if page == 0 {
                    return Err(CliError::Usage("`--page` is 1-based".to_owned()));
                }
                page_filter = Some(page);
                index += 1;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `text`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`text` accepts exactly one input PDF".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input =
        input.ok_or_else(|| CliError::Usage("`text` requires an input PDF path".to_owned()))?;
    let bytes = fs::read(&input)
        .map_err(|error| CliError::Runtime(format!("cannot read `{input}`: {error}")))?;
    // Plain-text input (.txt / .gb18030 / .gbk): decode GB18030/GBK to UTF-8
    // (K-05). Valid UTF-8 input passes through unchanged.
    let ext = Path::new(&input)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !bytes.starts_with(b"%PDF-") && matches!(ext.as_str(), "txt" | "gb18030" | "gbk" | "gb2312")
    {
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => pagella_encoding::decode_gb18030_str(&bytes)
                .map_err(|error| CliError::Runtime(format!("decoding {input}: {error}")))?,
        };
        if json_output {
            let payload = serde_json::json!({
                "schema": "pagella.text/v1",
                "encoding": "gb18030",
                "pages": [{"page": 1, "spans": [{"text": text}]}],
            });
            println!("{payload}");
        } else {
            print!("{text}");
            if !text.ends_with('\n') {
                println!();
            }
        }
        return Ok(EXIT_SUCCESS);
    }
    let document = match pagella_pdf::Document::open_with_password(bytes, password.as_deref()) {
        Ok(document) => document,
        Err(pagella_pdf::PdfError::InvalidPassword) => {
            return Err(CliError::Runtime(
                "pagella.crypto: bad password (incorrect PDF password or unsupported encryption)"
                    .to_owned(),
            ));
        }
        Err(pagella_pdf::PdfError::Encrypted) => {
            return Err(CliError::Runtime(
                "PDF is encrypted: pass `--password <password>`".to_owned(),
            ));
        }
        Err(error) => return Err(CliError::Runtime(format!("cannot parse PDF: {error}"))),
    };
    let pages = document
        .pages()
        .map_err(|error| CliError::Runtime(format!("cannot read page tree: {error}")))?;
    if let Some(page) = page_filter {
        if page > pages.len() {
            return Err(CliError::Usage(format!(
                "page {page} is out of range (document has {} page(s))",
                pages.len()
            )));
        }
    }
    if !json_output {
        use std::io::Write as _;
        let stdout = std::io::stdout();
        let mut writer = std::io::BufWriter::new(stdout.lock());
        for (index, page) in pages.iter().enumerate() {
            if page_filter.is_some_and(|selected| selected != index + 1) {
                continue;
            }
            pagella_pdf::text_extract::visit_page_text_with_document(&document, page, |span| {
                let _ = writeln!(writer, "{}", span.text);
            })
            .map_err(|error| CliError::Runtime(format!("page {}: {error}", index + 1)))?;
        }
        writer
            .flush()
            .map_err(|error| CliError::Runtime(format!("write stdout: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    let mut extracted = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        if page_filter.is_some_and(|selected| selected != index + 1) {
            continue;
        }
        extracted.push(
            pagella_pdf::text_extract::extract_page_text_with_document(&document, page, index)
                .map_err(|error| CliError::Runtime(format!("page {}: {error}", index + 1)))?,
        );
    }
    let pages_json: Vec<serde_json::Value> = extracted
        .iter()
        .map(|page| {
            let spans: Vec<serde_json::Value> = page
                .spans
                .iter()
                .map(|span| {
                    let (red, green, blue) = span.fill_color.to_rgb();
                    serde_json::json!({
                        "text": span.text,
                        "font": span.font_name,
                        "font_size": span.font_size,
                        "baseline": span.baseline,
                        "bbox": span.bbox,
                        "render_mode": span.render_mode,
                        "fill_color": [red, green, blue],
                    })
                })
                .collect();
            serde_json::json!({
                "page": page.page_index + 1,
                "width": page.width,
                "height": page.height,
                "spans": spans,
            })
        })
        .collect();
    let output = serde_json::json!({
        "schema": "pagella.text/v1",
        "pages": pages_json,
    });
    println!("{output}");
    Ok(EXIT_SUCCESS)
}

fn run_info(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut password: Option<String> = None;
    let mut json_output = false;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => {
                json_output = true;
                index += 1;
            }
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `info`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage("`info` accepts one input file".to_owned()));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| CliError::Usage("`info` requires an input PDF".to_owned()))?;
    let bytes = fs::read(&input)
        .map_err(|error| CliError::Runtime(format!("cannot read `{input}`: {error}")))?;
    let size = bytes.len();
    let document = pagella_pdf::Document::open_with_password(bytes, password.as_deref())
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let pages = document
        .pages()
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let mut info = std::collections::BTreeMap::new();
    if let Some(value) = document.trailer.get("Info") {
        if let Some(dict) = document.resolve(value).as_dict_like() {
            for (key, entry) in dict.entries() {
                let resolved = document.resolve(entry);
                let text = resolved
                    .as_bytes()
                    .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                    .unwrap_or_else(|| format!("{resolved:?}"));
                info.insert(key.clone(), text);
            }
        }
    }
    let annotation_count: usize = pages
        .iter()
        .filter_map(|page| {
            page.dict
                .get("Annots")
                .map(|value| document.resolve(value))
                .and_then(|value| value.as_array().map(<[pagella_pdf::Object]>::to_vec))
                .map(|items| items.len())
        })
        .sum();
    let has_outlines = document
        .catalog()
        .is_ok_and(|catalog| catalog.get("Outlines").is_some());
    let xmp = pagella_write::read_xmp(&document)
        .ok()
        .flatten()
        .map(|packet| pagella_write::summarize_xmp(&packet))
        .unwrap_or_default();
    if json_output {
        let payload = serde_json::json!({
            "schema": "pagella.info/v1",
            "path": input,
            "version": document.version,
            "bytes": size,
            "pages": pages.len(),
            "encrypted": document.is_encrypted(),
            "annotations": annotation_count,
            "has_outlines": has_outlines,
            "xmp": {
                "title": xmp.title,
                "creator": xmp.creator,
                "language": xmp.language,
                "pdfa_part": xmp.pdfa_part,
                "pdfa_conformance": xmp.pdfa_conformance,
                "creator_tool": xmp.creator_tool,
                "producer": xmp.producer,
            },
            "page_sizes": pages.iter().map(|p| serde_json::json!({
                "page": p.index + 1,
                "width": p.width(),
                "height": p.height(),
                "rotate": p.rotate,
            })).collect::<Vec<_>>(),
            "info": info,
        });
        println!("{payload}");
    } else {
        println!(
            "version={} pages={} encrypted={} bytes={size} annotations={annotation_count} outlines={has_outlines}",
            document.version,
            pages.len(),
            document.is_encrypted()
        );
        for page in &pages {
            println!(
                "page {} size={:.3}x{:.3} rotate={}",
                page.index + 1,
                page.width(),
                page.height(),
                page.rotate
            );
        }
        for (key, value) in info {
            println!("info {key}={value}");
        }
        if let Some(title) = xmp.title {
            println!("xmp title={title}");
        }
        if let Some(part) = xmp.pdfa_part {
            println!(
                "xmp pdfa part={part} conformance={}",
                xmp.pdfa_conformance.unwrap_or_default()
            );
        }
        if let Some(tool) = xmp.creator_tool {
            println!("xmp creator_tool={tool}");
        }
        if let Some(producer) = xmp.producer {
            println!("xmp producer={producer}");
        }
    }
    Ok(EXIT_SUCCESS)
}

fn run_diff(args: &[String]) -> Result<u8, CliError> {
    let mut paths: Vec<String> = Vec::new();
    let mut threshold: u8 = 16;
    let mut min_ssim: Option<f64> = None;
    let mut show_regions = false;
    let mut show_heatmap = false;
    let mut json_output = false;
    let mut mask_path: Option<String> = None;
    let mut region_gap: usize = 4;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--region-gap" => {
                let value = option_value(args, index, arg)?;
                region_gap = value.parse::<usize>().map_err(|_| {
                    CliError::Usage(format!("invalid `--region-gap` value `{value}`"))
                })?;
                index += 2;
            }
            other if other.starts_with("--region-gap=") => {
                let value = &other["--region-gap=".len()..];
                region_gap = value.parse::<usize>().map_err(|_| {
                    CliError::Usage(format!("invalid `--region-gap` value `{value}`"))
                })?;
                index += 1;
            }
            "--threshold" => {
                let value = option_value(args, index, arg)?;
                threshold = value.parse().map_err(|_| {
                    CliError::Usage(format!("invalid `--threshold` value `{value}`"))
                })?;
                index += 2;
            }
            "--min-ssim" => {
                let value = option_value(args, index, arg)?;
                let parsed: f64 = value.parse().map_err(|_| {
                    CliError::Usage(format!("invalid `--min-ssim` value `{value}`"))
                })?;
                if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
                    return Err(CliError::Usage(format!(
                        "`--min-ssim` must be a finite value in 0..=1 (got `{value}`)"
                    )));
                }
                min_ssim = Some(parsed);
                index += 2;
            }
            "--regions" => {
                show_regions = true;
                index += 1;
            }
            "--heatmap" => {
                show_heatmap = true;
                index += 1;
            }
            "--mask" => {
                mask_path = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--mask=") => {
                mask_path = Some(other["--mask=".len()..].to_owned());
                index += 1;
            }
            "--json" => {
                json_output = true;
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `diff`"
                )));
            }
            positional => {
                paths.push(positional.to_owned());
                index += 1;
            }
        }
    }
    if paths.len() != 2 {
        return Err(CliError::Usage(
            "`diff` requires a reference PNG and an actual PNG".to_owned(),
        ));
    }
    let load = |path: &str| -> Result<(usize, usize, Vec<u8>), CliError> {
        let bytes = fs::read(path)
            .map_err(|error| CliError::Runtime(format!("cannot read `{path}`: {error}")))?;
        pagella_render::png::decode_rgb(&bytes)
            .ok_or_else(|| CliError::Runtime(format!("cannot decode PNG `{path}`")))
    };
    let (reference_width, reference_height, reference) = load(&paths[0])?;
    let (actual_width, actual_height, actual) = load(&paths[1])?;
    if (reference_width, reference_height) != (actual_width, actual_height) {
        return Err(CliError::Validation(format!(
            "size mismatch: reference {reference_width}x{reference_height}, actual {actual_width}x{actual_height}"
        )));
    }
    let stats = pagella_render::diff::compare_rgb(
        reference_width,
        reference_height,
        &reference,
        &actual,
        threshold,
    )
    .ok_or_else(|| CliError::Runtime("cannot compare images".to_owned()))?;
    if let Some(path) = mask_path {
        let mask = pagella_render::diff::diff_mask_rgb(
            reference_width,
            reference_height,
            &reference,
            &actual,
            threshold,
        )
        .ok_or_else(|| CliError::Runtime("cannot build difference mask".to_owned()))?;
        let png = pagella_render::png::encode_rgb(reference_width, reference_height, &mask);
        fs::write(&path, png)
            .map_err(|error| CliError::Runtime(format!("cannot write `{path}`: {error}")))?;
    }
    let regions = if show_regions || json_output {
        pagella_render::diff::diff_regions(
            reference_width,
            reference_height,
            &reference,
            &actual,
            threshold,
            region_gap,
        )
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    let heatmap = if show_heatmap || json_output {
        pagella_render::diff::diff_heatmap(
            reference_width,
            reference_height,
            &reference,
            &actual,
            threshold,
        )
    } else {
        None
    };
    if json_output {
        let payload = serde_json::json!({
            "schema": "pagella.diff/v1",
            "width": stats.width,
            "height": stats.height,
            "ssim": stats.ssim,
            "mean_abs_diff": stats.mean_abs_diff,
            "changed_pixels": stats.changed_ratio,
            "threshold": threshold,
            "regions": regions.iter().map(|region| serde_json::json!({
                "x0": region.bounds[0],
                "y0": region.bounds[1],
                "x1": region.bounds[2],
                "y1": region.bounds[3],
                "pixels": region.pixels,
            })).collect::<Vec<_>>(),
            "heatmap": heatmap,
        });
        println!("{payload}");
    } else {
        println!(
            "size={}x{} ssim={:.6} mean_abs_diff={:.3} changed_pixels={:.6} threshold={threshold}",
            stats.width, stats.height, stats.ssim, stats.mean_abs_diff, stats.changed_ratio
        );
        for region in &regions {
            println!(
                "region x0={} y0={} x1={} y1={} pixels={}",
                region.bounds[0],
                region.bounds[1],
                region.bounds[2],
                region.bounds[3],
                region.pixels
            );
        }
        if let Some(heatmap) = heatmap {
            print!("{heatmap}");
        }
    }
    if let Some(minimum) = min_ssim {
        if stats.ssim < minimum {
            return Ok(EXIT_VALIDATION);
        }
    }
    Ok(EXIT_SUCCESS)
}

fn run_edit(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut ops_path: Option<String> = None;
    let mut rebuild = false;
    let mut objstm = false;
    let mut reflow = "off".to_owned();
    let mut password: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--ops" => {
                ops_path = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--ops=") => {
                ops_path = Some(other["--ops=".len()..].to_owned());
                index += 1;
            }
            "--reflow" => {
                reflow = option_value(args, index, arg)?;
                index += 2;
            }
            other if other.starts_with("--reflow=") => {
                reflow = other["--reflow=".len()..].to_owned();
                index += 1;
            }
            "--rebuild" => {
                rebuild = true;
                index += 1;
            }
            "--objstm" => {
                objstm = true;
                index += 1;
            }
            other if other.starts_with("-o=") => {
                output = Some(other["-o=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `edit`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`edit` accepts exactly one input file".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| CliError::Usage("`edit` requires an input PDF".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`edit` requires `-o <out.pdf>`".to_owned()))?;
    let ops_path = ops_path
        .ok_or_else(|| CliError::Usage("`edit` requires `--ops <edit.json>`".to_owned()))?;
    let data = fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let original_bytes = data.clone();
    let document = pagella_pdf::Document::open_with_password(data, password.as_deref())
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let ops_text = fs::read_to_string(&ops_path)
        .map_err(|error| CliError::Runtime(format!("{ops_path}: {error}")))?;
    let ops: serde_json::Value = serde_json::from_str(&ops_text)
        .map_err(|error| CliError::Usage(format!("invalid ops JSON: {error}")))?;
    let object = ops
        .as_object()
        .ok_or_else(|| CliError::Usage("ops JSON must be an object".to_owned()))?;
    let mut edit = pagella_write::InfoEdit::default();
    let mut rotations: Option<Vec<Option<i32>>> = None;
    let mut page_selection: Option<Vec<usize>> = None;
    let mut form_values: Vec<(String, Vec<String>)> = Vec::new();
    let mut insertions: Vec<(usize, String)> = Vec::new();
    let mut annotation_edits: Vec<pagella_write::AnnotationEdit> = Vec::new();
    let mut xmp_packet: Option<String> = None;
    let mut remove_xmp = false;
    let mut text_block: Option<pagella_write::TextBlock> = None;
    let mut text_block_font: Option<String> = None;
    let mut text_replacement: Option<pagella_write::TextReplacement> = None;
    let mut text_removal: Option<pagella_write::TextRemoval> = None;
    let mut image_spec: Option<(usize, [f64; 4], String)> = None;
    let mut attach_specs: Vec<(String, String, String)> = Vec::new();
    let mut detach_names: Vec<String> = Vec::new();
    for (key, value) in object {
        match key.as_str() {
            "info" => {
                let entries = value
                    .as_object()
                    .ok_or_else(|| CliError::Usage("`info` must be an object".to_owned()))?;
                for (name, text) in entries {
                    let text = text.as_str().ok_or_else(|| {
                        CliError::Usage(format!("`info.{name}` must be a string"))
                    })?;
                    edit.entries.push((name.clone(), text.to_owned()));
                }
            }
            "remove_info" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`remove_info` must be an array".to_owned()))?;
                for item in items {
                    let name = item.as_str().ok_or_else(|| {
                        CliError::Usage("`remove_info` items must be strings".to_owned())
                    })?;
                    edit.remove.push(name.to_owned());
                }
            }
            "rotate" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`rotate` must be an array".to_owned()))?;
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    if item.is_null() {
                        values.push(None);
                        continue;
                    }
                    let angle = item
                        .as_i64()
                        .and_then(|angle| i32::try_from(angle).ok())
                        .ok_or_else(|| {
                            CliError::Usage(
                                "`rotate` entries must be integer degrees or null".to_owned(),
                            )
                        })?;
                    values.push(Some(angle));
                }
                rotations = Some(values);
            }
            "form" => {
                let entries = value
                    .as_object()
                    .ok_or_else(|| CliError::Usage("`form` must be an object".to_owned()))?;
                for (name, text) in entries {
                    let values = if let Some(text) = text.as_str() {
                        vec![text.to_owned()]
                    } else if let Some(items) = text.as_array() {
                        items
                            .iter()
                            .map(|item| {
                                item.as_str().map(str::to_owned).ok_or_else(|| {
                                    CliError::Usage(format!(
                                        "`form.{name}` array items must be strings"
                                    ))
                                })
                            })
                            .collect::<Result<Vec<_>, _>>()?
                    } else {
                        return Err(CliError::Usage(format!(
                            "`form.{name}` must be a string or array of strings"
                        )));
                    };
                    form_values.push((name.clone(), values));
                }
            }
            "insert" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`insert` must be an array".to_owned()))?;
                for item in items {
                    let entry = item.as_object().ok_or_else(|| {
                        CliError::Usage("`insert` items must be objects".to_owned())
                    })?;
                    let after = entry
                        .get("after")
                        .and_then(|value| value.as_u64())
                        .and_then(|value| usize::try_from(value).ok())
                        .ok_or_else(|| {
                            CliError::Usage(
                                "`insert.after` must be a non-negative integer".to_owned(),
                            )
                        })?;
                    let file = entry
                        .get("file")
                        .and_then(|value| value.as_str())
                        .filter(|file| !file.is_empty())
                        .ok_or_else(|| {
                            CliError::Usage("`insert.file` must be a path".to_owned())
                        })?;
                    insertions.push((after, file.to_owned()));
                }
            }
            "xmp" => {
                xmp_packet = Some(
                    value
                        .as_str()
                        .ok_or_else(|| CliError::Usage("`xmp` must be a string".to_owned()))?
                        .to_owned(),
                );
            }
            "remove_xmp" => {
                remove_xmp = value
                    .as_bool()
                    .ok_or_else(|| CliError::Usage("`remove_xmp` must be a boolean".to_owned()))?;
            }
            "annotations" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`annotations` must be an array".to_owned()))?;
                for item in items {
                    let entry = item.as_object().ok_or_else(|| {
                        CliError::Usage("`annotations` items must be objects".to_owned())
                    })?;
                    let action = entry
                        .get("action")
                        .and_then(|value| value.as_str())
                        .ok_or_else(|| {
                            CliError::Usage("`annotations.action` must be add or delete".to_owned())
                        })?;
                    let page = entry
                        .get("page")
                        .and_then(|value| value.as_u64())
                        .and_then(|value| usize::try_from(value).ok())
                        .filter(|page| *page >= 1)
                        .ok_or_else(|| {
                            CliError::Usage("`annotations.page` must be 1-based".to_owned())
                        })?;
                    match action {
                        "add" => {
                            let kind = entry
                                .get("kind")
                                .and_then(|value| value.as_str())
                                .and_then(|kind| match kind {
                                    "text" => Some(pagella_write::AnnotationKind::Text),
                                    "free_text" => Some(pagella_write::AnnotationKind::FreeText),
                                    "highlight" => Some(pagella_write::AnnotationKind::Highlight),
                                    "stamp" => Some(pagella_write::AnnotationKind::Stamp),
                                    _ => None,
                                })
                                .ok_or_else(|| {
                                    CliError::Usage(
                                        "`annotations.kind` must be text, free_text, highlight, or stamp"
                                            .to_owned(),
                                    )
                                })?;
                            let rect = entry
                                .get("rect")
                                .and_then(|value| value.as_array())
                                .filter(|values| values.len() == 4)
                                .and_then(|values| {
                                    values
                                        .iter()
                                        .map(|value| value.as_f64())
                                        .collect::<Option<Vec<f64>>>()
                                })
                                .and_then(|values| <[f64; 4]>::try_from(values).ok())
                                .ok_or_else(|| {
                                    CliError::Usage(
                                        "`annotations.rect` must be four numbers".to_owned(),
                                    )
                                })?;
                            let contents = entry
                                .get("contents")
                                .map(|value| {
                                    value.as_str().map(str::to_owned).ok_or_else(|| {
                                        CliError::Usage(
                                            "`annotations.contents` must be a string".to_owned(),
                                        )
                                    })
                                })
                                .transpose()?
                                .unwrap_or_default();
                            let color = entry
                                .get("color")
                                .map(|value| {
                                    let values = value
                                        .as_array()
                                        .filter(|values| values.len() == 3)
                                        .ok_or_else(|| {
                                            CliError::Usage(
                                                "`annotations.color` must be three numbers"
                                                    .to_owned(),
                                            )
                                        })?;
                                    let numbers = values
                                        .iter()
                                        .map(|value| value.as_f64())
                                        .collect::<Option<Vec<f64>>>()
                                        .ok_or_else(|| {
                                            CliError::Usage(
                                                "`annotations.color` must be numbers".to_owned(),
                                            )
                                        })?;
                                    <[f64; 3]>::try_from(numbers).map_err(|_| {
                                        CliError::Usage(
                                            "`annotations.color` must be three numbers".to_owned(),
                                        )
                                    })
                                })
                                .transpose()?;
                            annotation_edits.push(pagella_write::AnnotationEdit::Add(
                                pagella_write::AddAnnotation {
                                    page: page - 1,
                                    kind,
                                    rect,
                                    contents,
                                    color,
                                },
                            ));
                        }
                        "delete" => {
                            let index = entry
                                .get("index")
                                .and_then(|value| value.as_u64())
                                .and_then(|value| usize::try_from(value).ok())
                                .ok_or_else(|| {
                                    CliError::Usage(
                                        "`annotations.index` must be a zero-based integer"
                                            .to_owned(),
                                    )
                                })?;
                            annotation_edits.push(pagella_write::AnnotationEdit::Delete {
                                page: page - 1,
                                index,
                            });
                        }
                        "update" => {
                            let index = entry
                                .get("index")
                                .and_then(|value| value.as_u64())
                                .and_then(|value| usize::try_from(value).ok())
                                .ok_or_else(|| {
                                    CliError::Usage(
                                        "`annotations.index` must be a zero-based integer"
                                            .to_owned(),
                                    )
                                })?;
                            let rect = entry
                                .get("rect")
                                .map(|value| {
                                    let values = value
                                        .as_array()
                                        .filter(|values| values.len() == 4)
                                        .and_then(|values| {
                                            values
                                                .iter()
                                                .map(|item| item.as_f64())
                                                .collect::<Option<Vec<f64>>>()
                                        })
                                        .and_then(|values| <[f64; 4]>::try_from(values).ok())
                                        .ok_or_else(|| {
                                            CliError::Usage(
                                                "`annotations.rect` must be four numbers"
                                                    .to_owned(),
                                            )
                                        })?;
                                    Ok::<_, CliError>(values)
                                })
                                .transpose()?;
                            let contents = entry
                                .get("contents")
                                .map(|value| {
                                    value.as_str().map(str::to_owned).ok_or_else(|| {
                                        CliError::Usage(
                                            "`annotations.contents` must be a string".to_owned(),
                                        )
                                    })
                                })
                                .transpose()?;
                            let color = entry
                                .get("color")
                                .map(|value| {
                                    let values = value
                                        .as_array()
                                        .filter(|values| values.len() == 3)
                                        .and_then(|values| {
                                            values
                                                .iter()
                                                .map(|item| item.as_f64())
                                                .collect::<Option<Vec<f64>>>()
                                        })
                                        .and_then(|values| <[f64; 3]>::try_from(values).ok())
                                        .ok_or_else(|| {
                                            CliError::Usage(
                                                "`annotations.color` must be three numbers"
                                                    .to_owned(),
                                            )
                                        })?;
                                    Ok::<_, CliError>(values)
                                })
                                .transpose()?;
                            annotation_edits.push(pagella_write::AnnotationEdit::Update {
                                page: page - 1,
                                index,
                                rect,
                                contents,
                                color,
                            });
                        }
                        other => {
                            return Err(CliError::Usage(format!(
                                "unknown annotation action `{other}`"
                            )));
                        }
                    }
                }
            }
            "pages" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`pages` must be an array".to_owned()))?;
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    let page = item
                        .as_u64()
                        .and_then(|page| usize::try_from(page).ok())
                        .filter(|page| *page >= 1)
                        .ok_or_else(|| {
                            CliError::Usage(
                                "`pages` entries must be 1-based page numbers".to_owned(),
                            )
                        })?;
                    values.push(page - 1);
                }
                page_selection = Some(values);
            }
            "text_block" => {
                let entry = value
                    .as_object()
                    .ok_or_else(|| CliError::Usage("`text_block` must be an object".to_owned()))?;
                let page = json_page(entry.get("page"), "text_block.page")?;
                let position = json_numbers::<2>(entry.get("position"), "text_block.position")?;
                let size = match entry.get("size") {
                    Some(value) => value.as_f64().filter(|size| *size > 0.0).ok_or_else(|| {
                        CliError::Usage("`text_block.size` must be a positive number".to_owned())
                    })?,
                    None => 12.0,
                };
                let text = entry
                    .get("text")
                    .and_then(|value| value.as_str())
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| {
                        CliError::Usage("`text_block.text` must be a non-empty string".to_owned())
                    })?
                    .to_owned();
                let color = match entry.get("color") {
                    Some(_) => json_numbers::<3>(entry.get("color"), "text_block.color")?,
                    None => [0.0, 0.0, 0.0],
                };
                if let Some(font) = entry.get("font").and_then(|value| value.as_str()) {
                    text_block_font = Some(font.to_owned());
                }
                text_block = Some(pagella_write::TextBlock {
                    page,
                    position,
                    size,
                    text,
                    color,
                });
            }
            "replace_text" => {
                let entry = value.as_object().ok_or_else(|| {
                    CliError::Usage("`replace_text` must be an object".to_owned())
                })?;
                let page = json_page(entry.get("page"), "replace_text.page")?;
                let target = entry
                    .get("target")
                    .and_then(|value| value.as_str())
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| {
                        CliError::Usage(
                            "`replace_text.target` must be a non-empty string".to_owned(),
                        )
                    })?
                    .to_owned();
                let replacement = entry
                    .get("replacement")
                    .and_then(|value| value.as_str())
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| {
                        CliError::Usage(
                            "`replace_text.replacement` must be a non-empty string".to_owned(),
                        )
                    })?
                    .to_owned();
                text_replacement = Some(pagella_write::TextReplacement {
                    page,
                    target,
                    replacement,
                });
            }
            "remove_text" => {
                let entry = value
                    .as_object()
                    .ok_or_else(|| CliError::Usage("`remove_text` must be an object".to_owned()))?;
                let page = json_page(entry.get("page"), "remove_text.page")?;
                let target = entry
                    .get("target")
                    .and_then(|value| value.as_str())
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| {
                        CliError::Usage(
                            "`remove_text.target` must be a non-empty string".to_owned(),
                        )
                    })?
                    .to_owned();
                text_removal = Some(pagella_write::TextRemoval { page, target });
            }
            "image" => {
                let entry = value
                    .as_object()
                    .ok_or_else(|| CliError::Usage("`image` must be an object".to_owned()))?;
                let page = json_page(entry.get("page"), "image.page")?;
                let rect = json_numbers::<4>(entry.get("rect"), "image.rect")?;
                let file = entry
                    .get("file")
                    .and_then(|value| value.as_str())
                    .filter(|file| !file.is_empty())
                    .ok_or_else(|| CliError::Usage("`image.file` must be a path".to_owned()))?
                    .to_owned();
                image_spec = Some((page, rect, file));
            }
            "attach" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`attach` must be an array".to_owned()))?;
                for item in items {
                    let entry = item.as_object().ok_or_else(|| {
                        CliError::Usage("`attach` items must be objects".to_owned())
                    })?;
                    let name = entry
                        .get("name")
                        .and_then(|value| value.as_str())
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| {
                            CliError::Usage("`attach.name` must be a non-empty string".to_owned())
                        })?
                        .to_owned();
                    let file = entry
                        .get("file")
                        .and_then(|value| value.as_str())
                        .filter(|file| !file.is_empty())
                        .ok_or_else(|| CliError::Usage("`attach.file` must be a path".to_owned()))?
                        .to_owned();
                    let description = entry
                        .get("description")
                        .and_then(|value| value.as_str())
                        .unwrap_or("")
                        .to_owned();
                    attach_specs.push((name, file, description));
                }
            }
            "detach" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| CliError::Usage("`detach` must be an array".to_owned()))?;
                for item in items {
                    let name = item
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| {
                            CliError::Usage("`detach` items must be non-empty strings".to_owned())
                        })?;
                    detach_names.push(name.to_owned());
                }
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unsupported edit operation `{other}`"
                )));
            }
        }
    }
    if rotations.is_some() && page_selection.is_some() {
        return Err(CliError::Usage(
            "`rotate` and `pages` cannot be combined in one operation yet".to_owned(),
        ));
    }
    let has_info_edits = !edit.entries.is_empty() || !edit.remove.is_empty();
    let has_edits = has_info_edits
        || rotations.is_some()
        || page_selection.is_some()
        || !form_values.is_empty()
        || !insertions.is_empty()
        || !annotation_edits.is_empty()
        || xmp_packet.is_some()
        || remove_xmp
        || text_block.is_some()
        || text_replacement.is_some()
        || text_removal.is_some()
        || image_spec.is_some()
        || !attach_specs.is_empty()
        || !detach_names.is_empty();
    if xmp_packet.is_some() && remove_xmp {
        return Err(CliError::Usage(
            "`xmp` and `remove_xmp` cannot be combined".to_owned(),
        ));
    }
    if (text_block.is_some()
        || text_replacement.is_some()
        || text_removal.is_some()
        || image_spec.is_some())
        && (has_info_edits
            || rotations.is_some()
            || page_selection.is_some()
            || !form_values.is_empty()
            || !insertions.is_empty()
            || !annotation_edits.is_empty()
            || xmp_packet.is_some()
            || remove_xmp
            || (text_block.is_some()
                && (text_replacement.is_some() || text_removal.is_some() || image_spec.is_some()))
            || (text_replacement.is_some() && (text_removal.is_some() || image_spec.is_some()))
            || (text_removal.is_some() && image_spec.is_some()))
    {
        return Err(CliError::Usage(
            "`text_block`/`replace_text`/`image` cannot be combined with other edit operations yet"
                .to_owned(),
        ));
    }
    let has_attachment_edits = !attach_specs.is_empty() || !detach_names.is_empty();
    if has_attachment_edits
        && (has_info_edits
            || rotations.is_some()
            || page_selection.is_some()
            || !form_values.is_empty()
            || !insertions.is_empty()
            || !annotation_edits.is_empty()
            || xmp_packet.is_some()
            || remove_xmp
            || text_block.is_some()
            || text_replacement.is_some()
            || text_removal.is_some()
            || image_spec.is_some()
            || (!attach_specs.is_empty() && !detach_names.is_empty()))
    {
        return Err(CliError::Usage(
            "`attach`/`detach` cannot be combined with other edit operations yet".to_owned(),
        ));
    }
    if !annotation_edits.is_empty()
        && (rotations.is_some() || page_selection.is_some() || !insertions.is_empty())
    {
        return Err(CliError::Usage(
            "`annotations` cannot be combined with rotate/pages/insert yet".to_owned(),
        ));
    }
    if !insertions.is_empty()
        && (has_info_edits
            || rotations.is_some()
            || page_selection.is_some()
            || !form_values.is_empty()
            || !annotation_edits.is_empty())
    {
        return Err(CliError::Usage(
            "`insert` cannot be combined with other edit operations yet".to_owned(),
        ));
    }
    if !matches!(reflow.as_str(), "off" | "error" | "shrink" | "wrap") {
        return Err(CliError::Usage(
            "`--reflow` accepts `off`, `error`, `shrink`, or `wrap`".to_owned(),
        ));
    }
    if has_edits && (rebuild || objstm) {
        return Err(CliError::Usage(
            "`--rebuild`/`--objstm` currently require an empty ops object".to_owned(),
        ));
    }
    let saved = if objstm {
        pagella_write::rebuild_save_with_object_streams(&document)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else if rebuild {
        pagella_write::rebuild_save(&document)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else if !insertions.is_empty() {
        let ops_directory = Path::new(&ops_path)
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let mut current = original_bytes;
        for (after, file) in &insertions {
            let source_path = if Path::new(file).is_absolute() {
                PathBuf::from(file)
            } else {
                ops_directory.join(file)
            };
            let current_document = pagella_pdf::Document::open(current)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let source_data = fs::read(&source_path).map_err(|error| {
                CliError::Runtime(format!("{}: {error}", source_path.display()))
            })?;
            let source = pagella_pdf::Document::open(source_data).map_err(|error| {
                CliError::Runtime(format!("{}: {error}", source_path.display()))
            })?;
            let (updates, trailer) =
                pagella_write::insert_pages_after(&current_document, &source, *after)
                    .map_err(|error| CliError::Runtime(error.to_string()))?;
            current = pagella_write::incremental_save(&current_document, &updates, &trailer)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
        }
        current
    } else if let Some(block) = &text_block {
        let (updates, trailer) = if let Some(font_path) = &text_block_font {
            let font_data = fs::read(font_path)
                .map_err(|error| CliError::Runtime(format!("{font_path}: {error}")))?;
            pagella_write::add_text_block_utf8(&document, block, &font_data)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        } else {
            pagella_write::add_text_block(&document, block)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        };
        pagella_write::incremental_save(&document, &updates, &trailer)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else if let Some(removal) = &text_removal {
        let (updates, trailer) = pagella_write::remove_text_bytes(&document, removal)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        pagella_write::incremental_save(&document, &updates, &trailer)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else if let Some(replacement) = &text_replacement {
        let fit = if reflow == "off" {
            None
        } else {
            Some(
                pagella_write::estimate_text_replacement_fit(&document, replacement)
                    .map_err(|error| CliError::Runtime(error.to_string()))?,
            )
        };
        if reflow == "error" && fit.as_ref().is_some_and(|fit| fit.overflow) {
            let fit = fit.expect("fit checked above");
            return Err(CliError::Runtime(format!(
                "replacement width {:.3} exceeds available width {:.3}",
                fit.predicted_width, fit.available_width
            )));
        }
        if reflow == "wrap" {
            let (bytes, _lines) =
                pagella_write::reflow_text_replacement(&document, replacement, 1.2)
                    .map_err(|error| CliError::Runtime(error.to_string()))?;
            bytes
        } else if reflow == "shrink" && fit.as_ref().is_some_and(|fit| fit.overflow) {
            let fit = fit.expect("fit checked above");
            let (mut updates, _) = pagella_write::remove_text_bytes(
                &document,
                &pagella_write::TextRemoval {
                    page: replacement.page,
                    target: replacement.target.clone(),
                },
            )
            .map_err(|error| CliError::Runtime(error.to_string()))?;
            let (added, trailer) = pagella_write::add_text_block(
                &document,
                &pagella_write::TextBlock {
                    page: replacement.page,
                    position: fit.origin,
                    size: fit.shrink_font_size,
                    text: replacement.replacement.clone(),
                    color: [0.0, 0.0, 0.0],
                },
            )
            .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(added);
            pagella_write::incremental_save(&document, &updates, &trailer)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        } else {
            let (updates, trailer) = pagella_write::replace_text_bytes(&document, replacement)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            pagella_write::incremental_save(&document, &updates, &trailer)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        }
    } else if let Some((page, rect, file)) = &image_spec {
        let ops_directory = Path::new(&ops_path)
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let source_path = if Path::new(file).is_absolute() {
            PathBuf::from(file)
        } else {
            ops_directory.join(file)
        };
        let data = fs::read(&source_path)
            .map_err(|error| CliError::Runtime(format!("{}: {error}", source_path.display())))?;
        let (width, height, rgb) = pagella_render::png::decode_rgb(&data).ok_or_else(|| {
            CliError::Runtime(format!(
                "{}: image must be an 8-bit RGB PNG",
                source_path.display()
            ))
        })?;
        let placement = pagella_write::ImagePlacement {
            page: *page,
            rect: *rect,
            width,
            height,
            rgb,
        };
        let (updates, trailer) = pagella_write::insert_image(&document, &placement)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        pagella_write::incremental_save(&document, &updates, &trailer)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else if has_attachment_edits {
        let ops_directory = Path::new(&ops_path)
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let mut current = original_bytes;
        for (name, file, description) in &attach_specs {
            let source_path = if Path::new(file).is_absolute() {
                PathBuf::from(file)
            } else {
                ops_directory.join(file)
            };
            let data = fs::read(&source_path).map_err(|error| {
                CliError::Runtime(format!("{}: {error}", source_path.display()))
            })?;
            let current_document = pagella_pdf::Document::open(current)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let (updates, trailer) =
                pagella_write::add_attachment(&current_document, name, &data, description)
                    .map_err(|error| CliError::Runtime(error.to_string()))?;
            current = pagella_write::incremental_save(&current_document, &updates, &trailer)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
        }
        for name in &detach_names {
            let current_document = pagella_pdf::Document::open(current)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let (updates, trailer) = pagella_write::remove_attachment(&current_document, name)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            current = pagella_write::incremental_save(&current_document, &updates, &trailer)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
        }
        current
    } else if has_edits {
        let mut updates = Vec::new();
        let mut trailer = pagella_pdf::object::Dict::new();
        if has_info_edits {
            let (info_updates, info_trailer) = pagella_write::update_info(&document, &edit)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(info_updates);
            for (key, value) in info_trailer.entries() {
                trailer.insert(key.clone(), value.clone());
            }
        }
        if let Some(packet) = &xmp_packet {
            let (xmp_updates, _) = pagella_write::update_xmp(&document, packet.as_bytes())
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(xmp_updates);
        }
        if remove_xmp {
            let (xmp_updates, _) = pagella_write::remove_xmp(&document)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(xmp_updates);
        }
        if let Some(rotations) = rotations {
            let (rotation_updates, _) = pagella_write::rotate_pages(&document, &rotations)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(rotation_updates);
        }
        if let Some(selection) = page_selection {
            let (selection_updates, _) = pagella_write::select_pages(&document, &selection)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(selection_updates);
        }
        if !form_values.is_empty() {
            let (form_updates, _) = pagella_write::fill_form_multi(&document, &form_values)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(form_updates);
        }
        if !annotation_edits.is_empty() {
            let (annotation_updates, _) =
                pagella_write::edit_annotations(&document, &annotation_edits)
                    .map_err(|error| CliError::Runtime(error.to_string()))?;
            updates.extend(annotation_updates);
        }
        pagella_write::incremental_save(&document, &updates, &trailer)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else {
        pagella_write::incremental_save(&document, &[], &pagella_pdf::object::Dict::new())
            .map_err(|error| CliError::Runtime(error.to_string()))?
    };
    fs::write(&output, &saved).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    println!("wrote {output} ({} bytes)", saved.len());
    Ok(EXIT_SUCCESS)
}

fn run_merge(args: &[String]) -> Result<u8, CliError> {
    let mut output: Option<String> = None;
    let mut inputs: Vec<String> = Vec::new();
    let mut password: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("-o=") => {
                output = Some(other["-o=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `merge`"
                )));
            }
            positional => {
                inputs.push(positional.to_owned());
                index += 1;
            }
        }
    }
    let output =
        output.ok_or_else(|| CliError::Usage("`merge` requires `-o <out.pdf>`".to_owned()))?;
    if inputs.is_empty() {
        return Err(CliError::Usage(
            "`merge` requires at least one input PDF".to_owned(),
        ));
    }
    let mut documents = Vec::with_capacity(inputs.len());
    for input in &inputs {
        let data =
            fs::read(input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
        let document = pagella_pdf::Document::open_with_password(data, password.as_deref())
            .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
        documents.push(document);
    }
    let references: Vec<&pagella_pdf::Document> = documents.iter().collect();
    let saved = pagella_write::merge_documents(&references)
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    fs::write(&output, &saved).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    println!("wrote {output} ({} bytes)", saved.len());
    Ok(EXIT_SUCCESS)
}

fn parse_page_ranges(spec: &str) -> Result<Vec<(usize, usize)>, CliError> {
    let mut ranges = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(CliError::Usage("empty page range".to_owned()));
        }
        let (start, end) = match part.split_once('-') {
            Some((start, end)) => {
                let start: usize = start
                    .trim()
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid page range `{part}`")))?;
                let end: usize = end
                    .trim()
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid page range `{part}`")))?;
                if start == 0 || end == 0 || start > end {
                    return Err(CliError::Usage(format!(
                        "invalid page range `{part}` (1-based, start <= end)"
                    )));
                }
                (start, end)
            }
            None => {
                let page: usize = part
                    .parse()
                    .map_err(|_| CliError::Usage(format!("invalid page number `{part}`")))?;
                if page == 0 {
                    return Err(CliError::Usage("page numbers are 1-based".to_owned()));
                }
                (page, page)
            }
        };
        ranges.push((start, end));
    }
    Ok(ranges)
}

fn run_split(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut ranges_spec: Option<String> = None;
    let mut password: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--pages" => {
                ranges_spec = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--pages=") => {
                ranges_spec = Some(other["--pages=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with("-o=") => {
                output = Some(other["-o=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `split`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`split` accepts exactly one input PDF".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| CliError::Usage("`split` requires an input PDF".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`split` requires `-o <output-dir>`".to_owned()))?;
    let ranges_spec = ranges_spec
        .ok_or_else(|| CliError::Usage("`split` requires `--pages <range>`".to_owned()))?;
    let ranges = parse_page_ranges(&ranges_spec)?;
    let data = fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let document = pagella_pdf::Document::open_with_password(data, password.as_deref())
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    fs::create_dir_all(&output).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    for (start, end) in ranges {
        let selection: Vec<usize> = (start - 1..end).collect();
        let (updates, trailer) = pagella_write::select_pages(&document, &selection)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        let saved = pagella_write::incremental_save(&document, &updates, &trailer)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        let name = if start == end {
            format!("page-{start}.pdf")
        } else {
            format!("pages-{start}-{end}.pdf")
        };
        let path = Path::new(&output).join(&name);
        fs::write(&path, &saved)
            .map_err(|error| CliError::Runtime(format!("{}: {error}", path.display())))?;
        println!("wrote {} ({} bytes)", path.display(), saved.len());
    }
    Ok(EXIT_SUCCESS)
}

fn run_sign(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut certificate: Option<String> = None;
    let mut private_key: Option<String> = None;
    let mut output: Option<String> = None;
    let mut visible = false;
    let mut digest = "sha256".to_owned();
    let mut pss = false;
    let mut gm = false;
    let mut ecdsa = false;
    let mut timestamp: Option<String> = None;
    let mut password: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--ecdsa" => {
                ecdsa = true;
                index += 1;
            }
            "--timestamp" => {
                timestamp = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--timestamp=") => {
                timestamp = Some(other["--timestamp=".len()..].to_owned());
                index += 1;
            }
            "--gm" => {
                gm = true;
                index += 1;
            }
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            "--digest" => {
                digest = option_value(args, index, arg)?;
                index += 2;
            }
            "--cert" => {
                certificate = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--key" => {
                private_key = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--visible" => {
                visible = true;
                index += 1;
            }
            "--pss" => {
                pss = true;
                index += 1;
            }
            other if other.starts_with("--cert=") => {
                certificate = Some(other["--cert=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with("--key=") => {
                private_key = Some(other["--key=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with("--digest=") => {
                digest = other["--digest=".len()..].to_owned();
                index += 1;
            }
            other if other.starts_with("-o=") => {
                output = Some(other["-o=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `sign`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`sign` accepts exactly one input PDF".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| CliError::Usage("`sign` requires an input PDF".to_owned()))?;
    let certificate = certificate
        .ok_or_else(|| CliError::Usage("`sign` requires `--cert <cert.pem>`".to_owned()))?;
    let private_key = private_key
        .ok_or_else(|| CliError::Usage("`sign` requires `--key <key.pem>`".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`sign` requires `-o <out.pdf>`".to_owned()))?;
    let data = fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let document = pagella_pdf::Document::open_with_password(data, password.as_deref())
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let certificate_data = fs::read(&certificate)
        .map_err(|error| CliError::Runtime(format!("{certificate}: {error}")))?;
    let key_data = fs::read(&private_key)
        .map_err(|error| CliError::Runtime(format!("{private_key}: {error}")))?;
    let signed = if gm {
        if pss || ecdsa {
            return Err(CliError::Usage(
                "`--gm` cannot be combined with `--pss` or `--ecdsa`".to_owned(),
            ));
        }
        pagella_write::sign_pdf_gm(&document, &certificate_data, &key_data, visible)
    } else if ecdsa {
        if pss {
            return Err(CliError::Usage(
                "`--ecdsa` cannot be combined with `--pss`".to_owned(),
            ));
        }
        pagella_write::sign_pdf_ecdsa_with_digest(
            &document,
            &certificate_data,
            &key_data,
            visible,
            &digest,
        )
    } else if pss {
        pagella_write::sign_pdf_pss_with_digest(
            &document,
            &certificate_data,
            &key_data,
            visible,
            &digest,
        )
    } else {
        pagella_write::sign_pdf_with_digest(
            &document,
            &certificate_data,
            &key_data,
            visible,
            &digest,
        )
    }
    .map_err(|error| CliError::Runtime(error.to_string()))?;
    let signed = if let Some(timestamp_path) = timestamp {
        let resp = fs::read(&timestamp_path)
            .map_err(|error| CliError::Runtime(format!("{timestamp_path}: {error}")))?;
        let signed_doc = pagella_pdf::Document::open(signed.clone())
            .map_err(|error| CliError::Runtime(format!("reopen signed PDF: {error}")))?;
        let field_name = signed_doc
            .catalog()
            .ok()
            .and_then(|catalog| {
                catalog
                    .get("AcroForm")
                    .map(|v| signed_doc.resolve(v))
                    .and_then(|o| o.as_dict_like().cloned())
            })
            .and_then(|form| {
                form.get("Fields")
                    .map(|v| signed_doc.resolve(v))
                    .and_then(|o| o.as_array().map(<[pagella_pdf::object::Object]>::to_vec))
            })
            .and_then(|fields| fields.last().cloned())
            .and_then(|field| signed_doc.resolve(&field).as_dict_like().cloned())
            .and_then(|dict| {
                dict.get("T").map(|v| signed_doc.resolve(v)).and_then(|v| {
                    v.as_bytes()
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                })
            })
            .ok_or_else(|| {
                CliError::Runtime("signed PDF has no named signature field".to_owned())
            })?;
        pagella_write::embed_timestamp_token(&signed_doc, &field_name, &resp)
            .map_err(|error| CliError::Runtime(error.to_string()))?
    } else {
        signed
    };
    fs::write(&output, &signed).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    println!("wrote {output} ({} bytes)", signed.len());
    Ok(EXIT_SUCCESS)
}

fn parse_ocr_bbox(
    value: Option<&serde_json::Value>,
    label: &str,
) -> Result<pagella_ir::Rect, CliError> {
    let [x, y, width, height] = json_numbers::<4>(value, label)?;
    Ok(pagella_ir::Rect::new(x, y, width, height))
}

fn parse_ocr_pages(
    value: &serde_json::Value,
) -> Result<Vec<pagella_understand::OcrPage>, CliError> {
    use pagella_ir::Color;
    use pagella_understand::{OcrBlock, OcrBlockKind, OcrLine, OcrPage};
    let pages: Vec<&serde_json::Value> = match value {
        serde_json::Value::Array(items) => items.iter().collect(),
        serde_json::Value::Object(_) => vec![value],
        _ => {
            return Err(CliError::Usage(
                "OCR input must be a page object or array of pages".to_owned(),
            ));
        }
    };
    let mut output = Vec::new();
    for (page_index, page) in pages.iter().enumerate() {
        let width = page
            .get("width")
            .and_then(serde_json::Value::as_f64)
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(595.0);
        let height = page
            .get("height")
            .and_then(serde_json::Value::as_f64)
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(842.0);
        let blocks_json = page
            .get("blocks")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| CliError::Usage(format!("page {page_index} requires `blocks` array")))?;
        let mut blocks = Vec::new();
        for (block_index, block) in blocks_json.iter().enumerate() {
            let label = format!("pages[{page_index}].blocks[{block_index}]");
            let bbox = parse_ocr_bbox(block.get("bbox"), &format!("{label}.bbox"))?;
            let kind_name = block
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("text");
            let lines_json = block
                .get("lines")
                .and_then(serde_json::Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut lines = Vec::new();
            for (line_index, line) in lines_json.iter().enumerate() {
                let line_label = format!("{label}.lines[{line_index}]");
                let text = line
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let line_bbox = if line.get("bbox").is_some() {
                    parse_ocr_bbox(line.get("bbox"), &format!("{line_label}.bbox"))?
                } else {
                    pagella_ir::Rect::default()
                };
                let font_size = line
                    .get("font_size")
                    .and_then(serde_json::Value::as_f64)
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .unwrap_or(12.0);
                let font_name = line
                    .get("font_name")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                let color = if let Some(color) = line.get("color") {
                    let [red, green, blue] =
                        json_numbers::<3>(Some(color), &format!("{line_label}.color"))?;
                    Color {
                        red: red.clamp(0.0, 1.0),
                        green: green.clamp(0.0, 1.0),
                        blue: blue.clamp(0.0, 1.0),
                    }
                } else {
                    Color::default()
                };
                lines.push(OcrLine {
                    bbox: line_bbox,
                    text,
                    font_size,
                    font_name,
                    color,
                });
            }
            let kind = match kind_name {
                "text" => OcrBlockKind::Text,
                "image" => OcrBlockKind::Image {
                    resource: block
                        .get("resource")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                    alt: block
                        .get("alt")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                },
                "formula" => OcrBlockKind::Formula {
                    text: block
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    display: block
                        .get("display")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(true),
                    source: pagella_ir::FormulaSource::Unknown,
                    raw: block
                        .get("raw")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                },
                "table" => OcrBlockKind::Table {
                    rows: block
                        .get("rows")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize,
                    columns: block
                        .get("columns")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize,
                },
                other => {
                    return Err(CliError::Usage(format!(
                        "{label}: unsupported OCR block kind `{other}`"
                    )));
                }
            };
            blocks.push(OcrBlock { bbox, kind, lines });
        }
        output.push(OcrPage {
            width,
            height,
            blocks,
        });
    }
    Ok(output)
}

fn ocr_pages_json(pages: &[pagella_understand::OcrPage]) -> serde_json::Value {
    use pagella_understand::OcrBlockKind;
    let pages_json: Vec<serde_json::Value> = pages
        .iter()
        .map(|page| {
            let blocks: Vec<serde_json::Value> = page
                .blocks
                .iter()
                .map(|block| {
                    let mut object = serde_json::Map::new();
                    object.insert(
                        "bbox".to_owned(),
                        serde_json::json!([
                            block.bbox.x,
                            block.bbox.y,
                            block.bbox.width,
                            block.bbox.height
                        ]),
                    );
                    match &block.kind {
                        OcrBlockKind::Text => {
                            object.insert("kind".to_owned(), serde_json::json!("text"));
                        }
                        OcrBlockKind::Image { resource, alt } => {
                            object.insert("kind".to_owned(), serde_json::json!("image"));
                            object
                                .insert("resource".to_owned(), serde_json::json!(resource.clone()));
                            object.insert("alt".to_owned(), serde_json::json!(alt.clone()));
                        }
                        OcrBlockKind::Formula {
                            text,
                            display,
                            source,
                            raw,
                        } => {
                            object.insert("kind".to_owned(), serde_json::json!("formula"));
                            object.insert("text".to_owned(), serde_json::json!(text.clone()));
                            object.insert("display".to_owned(), serde_json::json!(display));
                            object.insert(
                                "source".to_owned(),
                                serde_json::json!(format!("{source:?}").to_lowercase()),
                            );
                            object.insert("raw".to_owned(), serde_json::json!(raw.clone()));
                        }
                        OcrBlockKind::Table { rows, columns } => {
                            object.insert("kind".to_owned(), serde_json::json!("table"));
                            object.insert("rows".to_owned(), serde_json::json!(rows));
                            object.insert("columns".to_owned(), serde_json::json!(columns));
                        }
                    }
                    let lines: Vec<serde_json::Value> = block
                        .lines
                        .iter()
                        .map(|line| {
                            let (red, green, blue) =
                                (line.color.red, line.color.green, line.color.blue);
                            serde_json::json!({
                                "text": line.text,
                                "bbox": [
                                    line.bbox.x,
                                    line.bbox.y,
                                    line.bbox.width,
                                    line.bbox.height
                                ],
                                "font_size": line.font_size,
                                "font_name": line.font_name,
                                "color": [red, green, blue],
                            })
                        })
                        .collect();
                    object.insert("lines".to_owned(), serde_json::json!(lines));
                    serde_json::Value::Object(object)
                })
                .collect();
            serde_json::json!({
                "width": page.width,
                "height": page.height,
                "blocks": blocks,
            })
        })
        .collect();
    serde_json::json!({"pages": pages_json})
}

fn ocr_pages_from_pdf_bytes(bytes: &[u8]) -> Result<Vec<pagella_understand::OcrPage>, CliError> {
    use pagella_understand::{OcrBlock, OcrBlockKind, OcrLine, OcrPage};

    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| CliError::Runtime(format!("invalid PDF: {error}")))?;
    let pages = document
        .pages()
        .map_err(|error| CliError::Runtime(format!("failed to read PDF pages: {error}")))?;
    let mut output = Vec::with_capacity(pages.len());
    for (index, page) in pages.iter().enumerate() {
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&document, page, index)
                .map_err(|error| {
                    CliError::Runtime(format!("failed to extract PDF text: {error}"))
                })?;
        let mut spans = extracted.spans.clone();
        spans.sort_by(|left, right| {
            left.bbox[1]
                .total_cmp(&right.bbox[1])
                .then(left.bbox[0].total_cmp(&right.bbox[0]))
        });
        let mut lines: Vec<OcrLine> = Vec::new();
        for span in spans {
            let band = (span.bbox[1] / 8.0).round();
            if let Some(line) = lines.last_mut()
                && (line.bbox.y / 8.0).round() == band
            {
                line.text.push_str(&span.text);
                line.bbox.width = line.bbox.width.max(span.bbox[2] - line.bbox.x);
                line.bbox.height = line.bbox.height.max(span.bbox[3] - line.bbox.y);
                line.font_size = line.font_size.max(span.font_size);
                continue;
            }
            lines.push(OcrLine {
                bbox: pagella_ir::Rect::new(
                    span.bbox[0],
                    span.bbox[1],
                    (span.bbox[2] - span.bbox[0]).max(0.0),
                    (span.bbox[3] - span.bbox[1]).max(0.0),
                ),
                text: span.text.clone(),
                font_size: span.font_size,
                font_name: Some(span.font_name.clone()),
                ..OcrLine::default()
            });
        }
        let bbox = if let (Some(first), Some(last)) = (lines.first(), lines.last()) {
            pagella_ir::Rect::new(
                first.bbox.x,
                first.bbox.y,
                (last.bbox.x + last.bbox.width - first.bbox.x).max(0.0),
                (last.bbox.y + last.bbox.height - first.bbox.y).max(0.0),
            )
        } else {
            pagella_ir::Rect::new(0.0, 0.0, extracted.width, extracted.height)
        };
        output.push(OcrPage {
            width: extracted.width,
            height: extracted.height,
            blocks: if lines.is_empty() {
                Vec::new()
            } else {
                vec![OcrBlock {
                    bbox,
                    kind: OcrBlockKind::Text,
                    lines,
                }]
            },
        });
    }
    Ok(output)
}

/// Recognizes an RGB pixel buffer using the self-developed template OCR engine.
fn ocr_pages_from_rgb(
    rgb: &[u8],
    width: usize,
    height: usize,
    vertical: bool,
) -> Vec<pagella_understand::OcrPage> {
    let mut gray = Vec::with_capacity(width * height);
    for pixel in rgb.chunks_exact(3) {
        // Luma approximation (BT.601).
        let y = ((u32::from(pixel[0]) * 77 + u32::from(pixel[1]) * 150 + u32::from(pixel[2]) * 29)
            / 256) as u8;
        gray.push(y);
    }
    match pagella_understand::preprocess::GrayImage::new(width, height, gray) {
        Ok(image) => {
            let mut page = if vertical {
                pagella_understand::ocr_engine::recognize_gray_vertical(&image)
            } else {
                pagella_understand::ocr_engine::recognize_gray(&image)
            };
            // Annotate red seal regions ("红章") as image blocks.
            for rect in pagella_understand::ocr_engine::detect_red_seals(rgb, width, height) {
                page.blocks.push(pagella_understand::OcrBlock {
                    bbox: rect,
                    kind: pagella_understand::OcrBlockKind::Image {
                        resource: Some("seal".to_owned()),
                        alt: Some("red seal".to_owned()),
                    },
                    lines: Vec::new(),
                });
            }
            vec![page]
        }
        Err(_) => Vec::new(),
    }
}

/// Renders image-only PDF pages and runs template OCR on each page.
fn ocr_pages_from_scanned_pdf_bytes(
    bytes: &[u8],
    vertical: bool,
) -> Result<Vec<pagella_understand::OcrPage>, CliError> {
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| CliError::Runtime(format!("invalid PDF: {error}")))?;
    let pages = document
        .pages()
        .map_err(|error| CliError::Runtime(format!("failed to read PDF pages: {error}")))?;
    let mut output = Vec::with_capacity(pages.len());
    for page in &pages {
        let rendered = pagella_render::render_page(&document, page, 72.0).map_err(|error| {
            CliError::Runtime(format!("failed to render scanned page: {error}"))
        })?;
        let mut page_ocr =
            ocr_pages_from_rgb(&rendered.rgb, rendered.width, rendered.height, vertical)
                .into_iter()
                .next()
                .unwrap_or_default();
        page_ocr.width = rendered.width as f64;
        page_ocr.height = rendered.height as f64;
        output.push(page_ocr);
    }
    Ok(output)
}

fn ocr_pages_text(pages: &[pagella_understand::OcrPage]) -> String {
    let mut out = String::new();
    for page in pages {
        for block in &page.blocks {
            for line in &block.lines {
                out.push_str(&line.text);
                out.push('\n');
            }
        }
    }
    out
}

fn run_ocr(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut coordinates = false;
    let mut json_output = false;
    let mut vertical = false;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--vertical" => {
                vertical = true;
                index += 1;
            }
            "--json" => {
                json_output = true;
                index += 1;
            }
            "-o" | "--output" => {
                output = Some(PathBuf::from(option_value(args, index, arg)?));
                index += 2;
            }
            "--lang" => {
                let _ = option_value(args, index, arg)?;
                index += 2;
            }
            "--coordinates" => {
                coordinates = true;
                index += 1;
            }
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `ocr`"
                )));
            }
            other => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`ocr` accepts a single input file".to_owned(),
                    ));
                }
                input = Some(PathBuf::from(other));
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| CliError::Usage("`ocr` requires an input file".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`ocr` requires `-o <out.md>`".to_owned()))?;
    let bytes = fs::read(&input).map_err(|error| {
        CliError::Runtime(format!("failed to read `{}`: {error}", input.display()))
    })?;
    let pages = if bytes.starts_with(b"%PDF-") {
        let text_pages = ocr_pages_from_pdf_bytes(&bytes)?;
        if text_pages.iter().all(|page| page.blocks.is_empty()) {
            ocr_pages_from_scanned_pdf_bytes(&bytes, vertical)?
        } else {
            text_pages
        }
    } else if bytes.starts_with(b"\x89PNG") {
        let (width, height, rgb) = pagella_render::png::decode_rgb(&bytes)
            .ok_or_else(|| CliError::Runtime("invalid PNG image".to_owned()))?;
        ocr_pages_from_rgb(&rgb, width, height, vertical)
    } else {
        let text = String::from_utf8_lossy(&bytes);
        let value: serde_json::Value = serde_json::from_str(&text)
            .map_err(|error| CliError::Usage(format!("invalid OCR JSON: {error}")))?;
        parse_ocr_pages(&value)?
    };
    let content = if json_output {
        let mut payload = ocr_pages_json(&pages);
        payload["schema"] = serde_json::json!("pagella.ocr/v1");
        format!("{payload}\n")
    } else {
        format!(
            "{}\n",
            pagella_understand::markdown::ocr_to_markdown(&pages, coordinates)
        )
    };
    fs::write(&output, content).map_err(|error| {
        CliError::Runtime(format!("failed to write `{}`: {error}", output.display()))
    })?;
    Ok(EXIT_SUCCESS)
}

fn run_models(args: &[String]) -> Result<u8, CliError> {
    let action = args.first().map(String::as_str).unwrap_or_default();
    if !matches!(action, "pull" | "verify" | "inspect") {
        return Err(CliError::Usage(
            "`models` supports `pull <name>`, `verify <name>`, and `inspect <name>`".to_owned(),
        ));
    }
    let mut name: Option<String> = None;
    let mut manifest: Option<PathBuf> = None;
    let mut cache_dir: Option<PathBuf> = None;
    let mut source_override: Option<String> = None;
    let mut index = 1usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--manifest" => {
                manifest = Some(PathBuf::from(option_value(args, index, arg)?));
                index += 2;
            }
            "--cache-dir" => {
                cache_dir = Some(PathBuf::from(option_value(args, index, arg)?));
                index += 2;
            }
            "--source" => {
                if action != "pull" {
                    return Err(CliError::Usage(
                        "`--source` is only valid for `models pull`".to_owned(),
                    ));
                }
                source_override = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `models {action}`"
                )));
            }
            other => {
                if name.is_some() {
                    return Err(CliError::Usage(format!(
                        "`models {action}` accepts one model name"
                    )));
                }
                name = Some(other.to_owned());
                index += 1;
            }
        }
    }
    let name = name.ok_or_else(|| CliError::Usage(format!("`models {action}` requires a name")))?;
    let manifest_path = manifest.unwrap_or_else(|| PathBuf::from("models/manifest.tsv"));
    let manifest_text = fs::read_to_string(&manifest_path).map_err(|error| {
        CliError::Runtime(format!(
            "failed to read manifest `{}`: {error}",
            manifest_path.display()
        ))
    })?;
    let specs = pagella_understand::models::parse_manifest(&manifest_text)
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    let spec = specs
        .into_iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| CliError::Runtime(format!("unknown model `{name}`")))?;
    let cache = cache_dir
        .or_else(|| env::var_os("PAGELLA_MODELS_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(".pagella/models"));
    if action == "verify" || action == "inspect" {
        let path = pagella_understand::models::verify_cached_model(&cache, &spec)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        if action == "verify" {
            println!("{} license={}", path.display(), spec.license);
            return Ok(EXIT_SUCCESS);
        }
        let lines = pagella_understand::models::inspect_cached_gguf(&path)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        println!("license={}", spec.license);
        for line in lines {
            println!("{line}");
        }
        return Ok(EXIT_SUCCESS);
    }
    let source = source_override.or_else(|| spec.source.clone()).ok_or_else(|| {
        CliError::Runtime(format!(
            "model `{name}` has no source; pass `--source <path>` or add a manifest source column"
        ))
    })?;
    let source_path = source.strip_prefix("file://").unwrap_or(&source);
    let bytes = if source.starts_with("http://") {
        pagella_understand::models::fetch_http_source(&source, 512 * 1024 * 1024)
            .map_err(|error| CliError::Runtime(format!("failed to fetch `{source}`: {error}")))?
    } else if source.starts_with("https://") {
        return Err(CliError::Runtime(format!(
            "HTTPS model download requires an external fetch; provide a local source or http:// URL for `{name}`"
        )));
    } else {
        fs::read(source_path).map_err(|error| {
            CliError::Runtime(format!(
                "failed to read model source `{source_path}`: {error}"
            ))
        })?
    };
    let installed = pagella_understand::models::install_model(&cache, &spec, &bytes)
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    println!("{}", installed.display());
    Ok(EXIT_SUCCESS)
}

fn run_math(args: &[String]) -> Result<u8, CliError> {
    let mut expression: Option<String> = None;
    let mut output: Option<PathBuf> = None;
    let mut mode = "latex".to_owned();
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "-o" | "--output" => {
                output = Some(PathBuf::from(option_value(args, index, arg)?));
                index += 2;
            }
            "--math" => {
                mode = option_value(args, index, arg)?;
                index += 2;
            }
            other if other.starts_with("--math=") => {
                mode = other["--math=".len()..].to_owned();
                index += 1;
            }
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `math`"
                )));
            }
            other => {
                if expression.is_some() {
                    return Err(CliError::Usage(
                        "`math` accepts a single formula argument".to_owned(),
                    ));
                }
                expression = Some(other.to_owned());
                index += 1;
            }
        }
    }
    let expression = expression
        .ok_or_else(|| CliError::Usage("`math` requires a formula expression".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`math` requires `-o <out.pdf>`".to_owned()))?;
    use pagella_ir::{Block, BlockKind, Document, FormulaNode, FormulaSource, Page, Rect};
    let (source, raw) = match mode.as_str() {
        "latex" => (FormulaSource::Unknown, None),
        "omml" => {
            pagella_typeset::math::parse_omml(&expression)
                .map_err(|error| CliError::Usage(error.to_string()))?;
            (FormulaSource::Omml, Some(expression.clone()))
        }
        other => {
            return Err(CliError::Usage(format!(
                "unsupported `--math` mode `{other}` (expected latex or omml)"
            )));
        }
    };
    if mode == "latex" {
        pagella_typeset::math::parse_latex(&expression)
            .map_err(|error| CliError::Usage(error.to_string()))?;
    }
    let document = Document {
        pages: vec![Page {
            width: 595.0,
            height: 842.0,
            blocks: vec![Block {
                bbox: Rect::new(72.0, 72.0, 451.0, 60.0),
                kind: BlockKind::Formula(FormulaNode {
                    text: expression,
                    display: true,
                    source,
                    raw,
                }),
                lines: Vec::new(),
                reading_order: 0,
            }],
            reading_order: Vec::new(),
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Unknown,
        losses: pagella_ir::source::ConversionLoss::default(),
    };
    let pdf = pagella_write::ir_to_pdf(&document)
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    fs::write(&output, pdf).map_err(|error| {
        CliError::Runtime(format!("failed to write `{}`: {error}", output.display()))
    })?;
    Ok(EXIT_SUCCESS)
}

/// Builds a single-page IR document from plain text (one block per line).
fn plain_text_to_ir(text: &str) -> pagella_ir::Document {
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for line in text.lines().map(str::trim_end) {
        if line.trim().is_empty() {
            continue;
        }
        let y = 72.0 + reading_order as f64 * 18.0;
        blocks.push(pagella_ir::Block {
            bbox: pagella_ir::Rect::new(72.0, y, 450.0, 14.0),
            kind: pagella_ir::BlockKind::Text(line.to_owned()),
            lines: vec![pagella_ir::Line {
                bbox: pagella_ir::Rect::new(72.0, y, 450.0, 14.0),
                baseline: y + 11.0,
                glyphs: Vec::new(),
                text: line.to_owned(),
                style: pagella_ir::Style::default(),
            }],
            reading_order,
        });
        reading_order += 1;
    }
    pagella_ir::Document {
        pages: vec![pagella_ir::Page {
            width: 595.0,
            height: 842.0,
            blocks,
            reading_order: (0..reading_order).collect(),
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Md,
        losses: pagella_ir::source::ConversionLoss::default(),
    }
}

/// Entry point for `convert`: single-file by default, batch when 2+ inputs.
fn run_convert_entry(args: &[String]) -> Result<u8, CliError> {
    let mut inputs: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-o" | "--output" | "--lang" | "--jobs" | "--font" => index += 2,
            other if other.starts_with('-') => index += 1,
            other => {
                inputs.push(other.to_owned());
                index += 1;
            }
        }
    }
    if inputs.len() <= 1 {
        return run_convert(args);
    }
    run_convert_batch(args, &inputs)
}

/// Batch conversion: every input is converted into `<out-dir>/<stem>.pdf`.
/// `--jobs N` bounds the number of concurrent worker threads.
fn run_convert_batch(args: &[String], inputs: &[String]) -> Result<u8, CliError> {
    let mut output: Option<String> = None;
    let mut font_path: Option<String> = None;
    let mut jobs: usize = 1;
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            "--jobs" => {
                let value = option_value(args, index, arg)?;
                jobs = value
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid `--jobs` value `{value}`")))?;
                if jobs == 0 {
                    return Err(CliError::Usage("`--jobs` must be >= 1".to_owned()));
                }
                index += 2;
            }
            "--lang" => {
                let _ = option_value(args, index, arg)?;
                index += 2;
            }
            "--font" => {
                font_path = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--output=") => {
                output = Some(other["--output=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with("--font=") => {
                font_path = Some(other["--font=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with("--jobs=") => {
                let value = &other["--jobs=".len()..];
                jobs = value
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid `--jobs` value `{value}`")))?;
                if jobs == 0 {
                    return Err(CliError::Usage("`--jobs` must be >= 1".to_owned()));
                }
                index += 1;
            }
            other if other.starts_with("--lang=") => index += 1,
            _ => index += 1,
        }
    }
    let output = output
        .ok_or_else(|| CliError::Usage("`convert` batch requires `-o <out-dir>`".to_owned()))?;
    let dir = Path::new(&output);
    fs::create_dir_all(dir).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    let pairs: Vec<(String, String)> = inputs
        .iter()
        .map(|input| {
            let path = Path::new(input);
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("out");
            let out = dir
                .join(format!("{stem}.pdf"))
                .to_string_lossy()
                .to_string();
            (input.clone(), out)
        })
        .collect();
    let batch_font = font_path.clone();
    let results: Vec<Result<(), String>> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for chunk in pairs.chunks(jobs.max(1)) {
            let batch_font = batch_font.clone();
            handles.push(scope.spawn(move || {
                chunk
                    .iter()
                    .map(|(input, out)| {
                        let mut args = vec![input.clone(), "-o".to_owned(), out.clone()];
                        if let Some(font) = &batch_font {
                            args.push("--font".to_owned());
                            args.push(font.clone());
                        }
                        run_convert(&args)
                            .map(|_| ())
                            .map_err(|error| format!("{input}: {error}"))
                    })
                    .collect::<Vec<_>>()
            }));
        }
        let mut all = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok(chunk) => all.extend(chunk),
                Err(_) => all.push(Err("conversion thread panicked".to_owned())),
            }
        }
        all
    });
    let failures: Vec<String> = results.into_iter().filter_map(Result::err).collect();
    if failures.is_empty() {
        println!("converted {} files into {output}", pairs.len());
        return Ok(EXIT_SUCCESS);
    }
    for failure in &failures {
        eprintln!("convert: {failure}");
    }
    Err(CliError::Runtime(format!(
        "{} of {} conversions failed",
        failures.len(),
        pairs.len()
    )))
}

fn run_convert(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut font_path: Option<String> = None;
    let mut list = false;
    let mut json = false;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--list" => {
                list = true;
                index += 1;
            }
            "--json" => {
                json = true;
                index += 1;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--output=") => {
                output = Some(other["--output=".len()..].to_owned());
                index += 1;
            }
            "--lang" => {
                let _ = option_value(args, index, arg)?;
                index += 2;
            }
            other if other.starts_with("--lang=") => {
                index += 1;
            }
            "--font" => {
                font_path = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--font=") => {
                font_path = Some(other["--font=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `convert`"
                )));
            }
            other if input.is_none() => {
                input = Some(other.to_owned());
                index += 1;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `convert`"
                )));
            }
        }
    }
    if list {
        const INPUTS: &[&str] = &[
            "docx", "doc", "epub", "ofd", "xlsx", "pptx", "ppt", "uof", "wps", "et", "dps", "ceb",
            "cebx", "sep", "xls", "caj", "kdh", "txt", "gb18030", "gbk", "json", "pdf",
        ];
        const OUTPUTS: &[&str] = &[
            "pdf", "docx", "xlsx", "pptx", "epub", "ofd", "uof", "wps", "et", "dps",
        ];
        if json {
            let payload = serde_json::json!({
                "schema": "pagella.convert-matrix/v1",
                "inputs": INPUTS,
                "outputs": OUTPUTS,
            });
            println!(
                "{}",
                serde_json::to_string(&payload)
                    .map_err(|error| CliError::Runtime(error.to_string()))?
            );
        } else {
            println!("inputs: {}", INPUTS.join(", "));
            println!("outputs: {}", OUTPUTS.join(", "));
        }
        return Ok(EXIT_SUCCESS);
    }
    let input =
        input.ok_or_else(|| CliError::Usage("`convert` requires an input file".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`convert` requires `-o <out.pdf>`".to_owned()))?;
    let output_extension = Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(
        output_extension.as_str(),
        "pdf" | "docx" | "xlsx" | "pptx" | "epub" | "ofd" | "uof" | "wps" | "et" | "dps"
    ) {
        let label = if output_extension.is_empty() {
            "(none)"
        } else {
            output_extension.as_str()
        };
        return Err(CliError::Usage(format!(
            "unsupported convert output extension `{label}` (expected pdf, docx, xlsx, pptx, epub, ofd, uof, wps, et, or dps)"
        )));
    }
    let custom_font =
        match &font_path {
            Some(path) => Some(fs::read(path).map_err(|error| {
                CliError::Runtime(format!("cannot read font `{path}`: {error}"))
            })?),
            None => None,
        };
    let input_path = Path::new(&input);
    let bytes = fs::read(input_path)
        .map_err(|error| CliError::Runtime(format!("cannot read `{input}`: {error}")))?;
    let extension = input_path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let (mut ir, images) = match extension.as_str() {
        "docx" => {
            let package = pagella_docx::DocxPackage::parse(&bytes).map_err(|error| {
                CliError::Runtime(format!("DOCX package parsing failed: {error}"))
            })?;
            let ir = pagella_docx::docx_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("DOCX conversion failed: {error}")))?;
            (ir, package.media)
        }
        "epub" => {
            let package = pagella_epub::EpubPackage::parse(&bytes).map_err(|error| {
                CliError::Runtime(format!("EPUB package parsing failed: {error}"))
            })?;
            let ir = pagella_epub::epub_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("EPUB conversion failed: {error}")))?;
            (ir, package.images)
        }
        "ofd" => {
            let package = pagella_ofd::OfdPackage::parse(&bytes).map_err(|error| {
                CliError::Runtime(format!("OFD package parsing failed: {error}"))
            })?;
            let ir = pagella_ofd::ofd_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("OFD conversion failed: {error}")))?;
            (ir, package.images)
        }
        "xlsx" => {
            let (ir, images) = pagella_xlsx::xlsx_to_ir_with_images(&bytes)
                .map_err(|error| CliError::Runtime(format!("XLSX conversion failed: {error}")))?;
            (ir, images)
        }
        "pptx" => {
            let ir = pagella_pptx::pptx_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("PPTX conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "uof" => {
            let ir = pagella_wps::uof_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("UOF conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "caj" | "kdh" => {
            let ir = pagella_caj::caj_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("CAJ conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "ceb" | "cebx" => {
            let ir = pagella_wps::ceb_to_ir(&bytes).map_err(|error| {
                CliError::Runtime(format!("CEB/CEBX conversion failed: {error}"))
            })?;
            (ir, std::collections::HashMap::new())
        }
        "sep" => {
            let ir = pagella_wps::sep_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("SEP conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "wps" | "et" | "dps" => {
            let ir = pagella_wps::wps_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("WPS conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "xls" => {
            let ir = pagella_xls::xls_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("XLS conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "doc" => {
            let ir = pagella_doc::doc_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("DOC conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "ppt" => {
            let ir = pagella_ppt::ppt_to_ir(&bytes)
                .map_err(|error| CliError::Runtime(format!("PPT conversion failed: {error}")))?;
            (ir, std::collections::HashMap::new())
        }
        "txt" | "gb18030" | "gbk" => {
            let text = match std::str::from_utf8(&bytes) {
                Ok(value) => value.to_owned(),
                Err(_) => pagella_encoding::decode_gb18030_str(&bytes).map_err(|error| {
                    CliError::Runtime(format!("GB18030 decoding failed: {error}"))
                })?,
            };
            (plain_text_to_ir(&text), std::collections::HashMap::new())
        }
        "json" => {
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|error| CliError::Usage(format!("invalid OCR JSON: {error}")))?;
            let pages = parse_ocr_pages(&value)?;
            (
                pagella_understand::ocr_to_ir(&pages),
                std::collections::HashMap::new(),
            )
        }
        "pdf" => {
            let pages = ocr_pages_from_pdf_bytes(&bytes)?;
            (
                pagella_understand::ocr_to_ir(&pages),
                std::collections::HashMap::new(),
            )
        }
        other => {
            return Err(CliError::Usage(format!(
                "unsupported convert input extension `{other}` (expected docx, doc, epub, ofd, xlsx, pptx, ppt, uof, wps, et, dps, ceb, cebx, sep, xls, caj, kdh, txt, gb18030, gbk, json, or pdf)"
            )));
        }
    };
    if ir.source_format == pagella_ir::source::SourceFormat::Docx && output_extension != "pdf" {
        for loss in pagella_ir::docx_page_mapping_losses(&ir) {
            eprintln!("warning: {}: {}", loss.kind, loss.message);
            ir.losses.record(loss.kind, loss.path, loss.message);
        }
    }
    if Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
    {
        let xlsx = pagella_xlsx::write::ir_to_xlsx_with_images(&ir, &images)
            .map_err(|error| CliError::Runtime(format!("XLSX writing failed: {error}")))?;
        fs::write(&output, xlsx)
            .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    if Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("docx"))
    {
        let (docx, losses) = pagella_docx::write::ir_to_docx_with_images(&ir, &images)
            .map_err(|error| CliError::Runtime(format!("DOCX writing failed: {error}")))?;
        for loss in &losses {
            eprintln!("warning: DOCX image loss: {}", loss.message);
        }
        fs::write(&output, docx)
            .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    if Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ofd"))
    {
        let ofd = pagella_ofd::ir_to_ofd(&ir)
            .map_err(|error| CliError::Runtime(format!("OFD writing failed: {error}")))?;
        fs::write(&output, ofd)
            .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    if Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "uof" | "wps" | "et" | "dps"
            )
        })
    {
        let uof = pagella_wps::ir_to_uof(&ir)
            .map_err(|error| CliError::Runtime(format!("UOF/WPS writing failed: {error}")))?;
        fs::write(&output, uof)
            .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    if Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("epub"))
    {
        let epub = pagella_epub::ir_to_epub(&ir)
            .map_err(|error| CliError::Runtime(format!("EPUB writing failed: {error}")))?;
        fs::write(&output, epub)
            .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    if Path::new(&output)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pptx"))
    {
        let (pptx, losses) = pagella_pptx::ir_to_pptx_with_images(&ir, &images)
            .map_err(|error| CliError::Runtime(format!("PPTX writing failed: {error}")))?;
        for loss in &losses {
            eprintln!("warning: PPTX image loss: {}", loss.message);
        }
        fs::write(&output, pptx)
            .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
        return Ok(EXIT_SUCCESS);
    }
    const SELFHOSTED_FONT: &[u8] = include_bytes!("../../../assets/fonts/PagellaSelfhosted.ttf");
    let has_non_ascii = ir.pages.iter().any(|page| {
        page.blocks.iter().any(|block| {
            let text = match &block.kind {
                pagella_ir::BlockKind::Text(text) => text.as_str(),
                _ => "",
            };
            !text.is_ascii() || block.lines.iter().any(|line| !line.text.is_ascii())
        })
    });
    let pdf = if let Some(font_bytes) = custom_font.as_deref() {
        if font_bytes.get(0..4) == Some(b"OTTO") {
            if !images.is_empty() {
                return Err(CliError::Runtime(
                    "CFF/OTF custom font with embedded images is unsupported".to_owned(),
                ));
            }
            pagella_write::ir_to_pdf_with_cff_font(&ir, font_bytes)
        } else if images.is_empty() {
            pagella_write::ir_to_pdf_with_font(&ir, font_bytes)
        } else {
            pagella_write::ir_to_pdf_with_font_and_images(&ir, font_bytes, &images)
        }
    } else if has_non_ascii {
        if images.is_empty() {
            pagella_write::ir_to_pdf_with_font(&ir, SELFHOSTED_FONT)
        } else {
            pagella_write::ir_to_pdf_with_font_and_images(&ir, SELFHOSTED_FONT, &images)
        }
    } else if images.is_empty() {
        pagella_write::ir_to_pdf(&ir)
    } else {
        pagella_write::ir_to_pdf_with_images(&ir, &images)
    }
    .map_err(|error| CliError::Runtime(format!("PDF writing failed: {error}")))?;
    fs::write(&output, pdf)
        .map_err(|error| CliError::Runtime(format!("cannot write `{output}`: {error}")))?;
    Ok(EXIT_SUCCESS)
}

fn run_tag(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut lang = "zh-CN".to_owned();
    let mut tolerance = 4.0f64;
    let mut password: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--output=") => {
                output = Some(other["--output=".len()..].to_owned());
                index += 1;
            }
            "--lang" => {
                lang = option_value(args, index, arg)?;
                index += 2;
            }
            other if other.starts_with("--lang=") => {
                lang = other["--lang=".len()..].to_owned();
                index += 1;
            }
            "--line-tolerance" => {
                let value = option_value(args, index, arg)?;
                tolerance = value.parse::<f64>().map_err(|_| {
                    CliError::Usage(format!("invalid `--line-tolerance` `{value}`"))
                })?;
                index += 2;
            }
            other if other.starts_with("--line-tolerance=") => {
                let value = &other["--line-tolerance=".len()..];
                tolerance = value.parse::<f64>().map_err(|_| {
                    CliError::Usage(format!("invalid `--line-tolerance` `{value}`"))
                })?;
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `tag`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`tag` accepts exactly one input file".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| CliError::Usage("`tag` requires an input PDF".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`tag` requires `-o <out.pdf>`".to_owned()))?;
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(CliError::Usage(
            "`--line-tolerance` must be a finite non-negative number".to_owned(),
        ));
    }
    let data = fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let document = pagella_pdf::Document::open_with_password(data, password.as_deref())
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let options = pagella_write::TagOptions {
        lang,
        line_tolerance: tolerance,
    };
    let (updates, trailer) = pagella_write::tag_document_pdfua(&document, &options)
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    let saved = pagella_write::incremental_save(&document, &updates, &trailer)
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    fs::write(&output, saved).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    println!(
        "tagged {input} -> {output} (lang={}, objects={})",
        options.lang,
        updates.len()
    );
    Ok(EXIT_SUCCESS)
}

fn run_forms(args: &[String]) -> Result<u8, CliError> {
    let Some(action) = args.first() else {
        return Err(CliError::Usage(
            "`forms` requires an action: `list` or `fill`".to_owned(),
        ));
    };
    match action.as_str() {
        "list" => {
            let mut input: Option<String> = None;
            let mut json = false;
            let mut password: Option<String> = None;
            let mut index = 1usize;
            while index < args.len() {
                let arg = args[index].as_str();
                match arg {
                    "--json" => {
                        json = true;
                        index += 1;
                    }
                    "--password" => {
                        password = Some(option_value(args, index, arg)?);
                        index += 2;
                    }
                    other if other.starts_with("--password=") => {
                        password = Some(other["--password=".len()..].to_owned());
                        index += 1;
                    }
                    other if other.starts_with('-') => {
                        return Err(CliError::Usage(format!(
                            "unexpected option `{other}` for `forms list`"
                        )));
                    }
                    other => {
                        if input.is_some() {
                            return Err(CliError::Usage(format!(
                                "unexpected argument `{other}` for `forms list`"
                            )));
                        }
                        input = Some(other.to_owned());
                        index += 1;
                    }
                }
            }
            let input = input
                .ok_or_else(|| CliError::Usage("`forms list` requires an input PDF".to_owned()))?;
            let data =
                fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
            let document = pagella_pdf::Document::open_with_password(data, password.as_deref())
                .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
            let fields = pagella_write::read_form_fields(&document)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            if json {
                let payload = serde_json::json!({
                    "schema": "pagella.forms/v1",
                    "fields": fields
                        .iter()
                        .map(|field| serde_json::json!({
                            "name": field.name,
                            "type": field.field_type,
                            "value": field.value,
                        }))
                        .collect::<Vec<_>>(),
                });
                println!(
                    "{}",
                    serde_json::to_string(&payload)
                        .map_err(|error| CliError::Runtime(error.to_string()))?
                );
            } else {
                for field in &fields {
                    println!("{}\t{}\t{}", field.name, field.field_type, field.value);
                }
            }
            Ok(EXIT_SUCCESS)
        }
        "fill" => {
            let mut input: Option<String> = None;
            let mut output: Option<String> = None;
            let mut values: Vec<(String, String)> = Vec::new();
            let mut index = 1usize;
            while index < args.len() {
                let arg = args[index].as_str();
                match arg {
                    "--set" => {
                        let pair = option_value(args, index, arg)?;
                        let Some((name, value)) = pair.split_once('=') else {
                            return Err(CliError::Usage("`--set` expects name=value".to_owned()));
                        };
                        values.push((name.to_owned(), value.to_owned()));
                        index += 2;
                    }
                    other if other.starts_with("--set=") => {
                        let pair = &other["--set=".len()..];
                        let Some((name, value)) = pair.split_once('=') else {
                            return Err(CliError::Usage("`--set` expects name=value".to_owned()));
                        };
                        values.push((name.to_owned(), value.to_owned()));
                        index += 1;
                    }
                    "-o" | "--output" => {
                        output = Some(option_value(args, index, arg)?);
                        index += 2;
                    }
                    other if other.starts_with("--output=") => {
                        output = Some(other["--output=".len()..].to_owned());
                        index += 1;
                    }
                    other if other.starts_with('-') => {
                        return Err(CliError::Usage(format!(
                            "unexpected option `{other}` for `forms fill`"
                        )));
                    }
                    other => {
                        if input.is_some() {
                            return Err(CliError::Usage(format!(
                                "unexpected argument `{other}` for `forms fill`"
                            )));
                        }
                        input = Some(other.to_owned());
                        index += 1;
                    }
                }
            }
            let input = input
                .ok_or_else(|| CliError::Usage("`forms fill` requires an input PDF".to_owned()))?;
            let output = output.ok_or_else(|| {
                CliError::Usage("`forms fill` requires `-o <out.pdf>`".to_owned())
            })?;
            if values.is_empty() {
                return Err(CliError::Usage(
                    "`forms fill` requires at least one `--set name=value`".to_owned(),
                ));
            }
            let data =
                fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
            let document = pagella_pdf::Document::open(data)
                .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
            let (updates, _) = pagella_write::fill_form(&document, &values)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let saved = pagella_write::incremental_save(
                &document,
                &updates,
                &pagella_pdf::object::Dict::new(),
            )
            .map_err(|error| CliError::Runtime(error.to_string()))?;
            fs::write(&output, &saved)
                .map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
            println!("wrote {output} ({} bytes)", saved.len());
            Ok(EXIT_SUCCESS)
        }
        other => Err(CliError::Usage(format!(
            "unknown `forms` action `{other}` (expected `list` or `fill`)"
        ))),
    }
}

fn run_sbom(args: &[String]) -> Result<u8, CliError> {
    let mut lock = PathBuf::from("Cargo.lock");
    let mut output: Option<PathBuf> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--lock" => {
                lock = PathBuf::from(option_value(args, index, arg)?);
                index += 2;
            }
            "-o" | "--output" => {
                output = Some(PathBuf::from(option_value(args, index, arg)?));
                index += 2;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `sbom`"
                )));
            }
            positional => {
                return Err(CliError::Usage(format!(
                    "`sbom` does not accept positional argument `{positional}`"
                )));
            }
        }
    }
    let text = fs::read_to_string(&lock)
        .map_err(|error| CliError::Runtime(format!("{}: {error}", lock.display())))?;
    let packages = sbom::parse_lockfile(&text);
    if packages.is_empty() {
        return Err(CliError::Runtime(format!(
            "{} contains no package entries",
            lock.display()
        )));
    }
    let bom = sbom::cyclone_dx_json(&packages);
    let rendered =
        serde_json::to_string_pretty(&bom).map_err(|error| CliError::Runtime(error.to_string()))?;
    match output {
        Some(path) => {
            fs::write(&path, format!("{rendered}\n"))
                .map_err(|error| CliError::Runtime(format!("{}: {error}", path.display())))?;
            println!(
                "wrote SBOM: {} ({} components)",
                path.display(),
                packages.len()
            );
        }
        None => println!("{rendered}"),
    }
    Ok(EXIT_SUCCESS)
}

fn gm_hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn gm_hex_decode(text: &str) -> Result<Vec<u8>, CliError> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return Err(CliError::Usage(
            "hex string must have even length".to_owned(),
        ));
    }
    (0..text.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&text[index..index + 2], 16).map_err(|_| {
                CliError::Usage(format!("invalid hex near `{}`", &text[index..index + 2]))
            })
        })
        .collect()
}

fn run_license(args: &[String]) -> Result<u8, CliError> {
    let Some(sub) = args.first() else {
        return Err(CliError::Usage(
            "`license` requires a subcommand: extract".to_owned(),
        ));
    };
    if sub != "extract" {
        return Err(CliError::Usage(format!(
            "unknown `license` subcommand `{sub}` (expected extract)"
        )));
    }
    let Some(path) = args.get(1) else {
        return Err(CliError::Usage(
            "`license extract` requires <file>".to_owned(),
        ));
    };
    let data = fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
    let fields = pagella_license::extract(&data)
        .map_err(|error| CliError::Runtime(format!("license extraction failed: {error}")))?;
    let json = fields.to_json();
    if args.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string(&json).map_err(|error| CliError::Runtime(error.to_string()))?
        );
    } else {
        println!("证照类型: {}", fields.kind);
        println!("名称: {}", fields.name);
        println!("证件号码: {}", fields.id_number);
        println!("住址: {}", fields.address);
        println!("发证机关: {}", fields.authority);
        println!("有效期: {}", fields.validity);
    }
    Ok(EXIT_SUCCESS)
}

fn run_invoice(args: &[String]) -> Result<u8, CliError> {
    let Some(sub) = args.first() else {
        return Err(CliError::Usage(
            "`invoice` requires a subcommand: extract".to_owned(),
        ));
    };
    if sub != "extract" {
        return Err(CliError::Usage(format!(
            "unknown `invoice` subcommand `{sub}` (expected extract)"
        )));
    }
    let Some(path) = args.get(1) else {
        return Err(CliError::Usage(
            "`invoice extract` requires <file>".to_owned(),
        ));
    };
    let data = fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
    let fields = if data.starts_with(b"\x89PNG") {
        let (width, height, rgb) = pagella_render::png::decode_rgb(&data)
            .ok_or_else(|| CliError::Runtime("invalid PNG image".to_owned()))?;
        let pages = ocr_pages_from_rgb(&rgb, width, height, false);
        pagella_invoice::extract_from_text(&ocr_pages_text(&pages))
    } else if data.starts_with(b"%PDF-") {
        let text_pages = ocr_pages_from_pdf_bytes(&data)?;
        let pages = if text_pages.iter().all(|page| page.blocks.is_empty()) {
            ocr_pages_from_scanned_pdf_bytes(&data, false)?
        } else {
            text_pages
        };
        pagella_invoice::extract_from_text(&ocr_pages_text(&pages))
    } else {
        pagella_invoice::extract(&data)
            .map_err(|error| CliError::Runtime(format!("invoice extraction failed: {error}")))?
    };
    let json = fields.to_json();
    if args.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string(&json).map_err(|error| CliError::Runtime(error.to_string()))?
        );
    } else {
        println!("发票号码: {}", fields.number);
        println!("发票代码: {}", fields.code);
        println!("开票日期: {}", fields.date);
        println!("购买方名称: {}", fields.buyer);
        println!("销售方名称: {}", fields.seller);
        println!("金额: {}", fields.amount);
        println!("税额: {}", fields.tax);
        println!("价税合计: {}", fields.total);
        println!("校验码: {}", fields.check_code);
    }
    Ok(EXIT_SUCCESS)
}

fn run_reverse(args: &[String]) -> Result<u8, CliError> {
    let Some(sub) = args.first() else {
        return Err(CliError::Usage(
            "`reverse` requires a subcommand: inspect".to_owned(),
        ));
    };
    if sub != "inspect" {
        return Err(CliError::Usage(format!(
            "unknown `reverse` subcommand `{sub}` (expected inspect)"
        )));
    }
    let Some(path) = args.get(1) else {
        return Err(CliError::Usage(
            "`reverse inspect` requires <file>".to_owned(),
        ));
    };
    let data = fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
    let lower = path.to_ascii_lowercase();
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        let cfb = pagella_cfb::CfbFile::parse(&data)
            .map_err(|error| CliError::Runtime(format!("CFB parse failed: {error}")))?;
        let streams: Vec<serde_json::Value> = cfb
            .stream_names()
            .into_iter()
            .map(|name| {
                let size = cfb.read_stream(name).map(|bytes| bytes.len()).unwrap_or(0);
                serde_json::json!({ "name": name, "size": size })
            })
            .collect();
        let payload = serde_json::json!({
            "schema": "pagella.reverse/v1",
            "kind": "cfb",
            "entries": cfb.entries().len(),
            "streams": streams,
        });
        println!(
            "{}",
            serde_json::to_string(&payload)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        );
        return Ok(EXIT_SUCCESS);
    }
    if lower.ends_with(".caj") || lower.ends_with(".kdh") {
        let caj = pagella_caj::parse_caj(&data)
            .map_err(|error| CliError::Runtime(format!("CAJ parse failed: {error}")))?;
        let toc: Vec<serde_json::Value> = caj
            .pages
            .iter()
            .map(|page| {
                serde_json::json!({
                    "number": page.number,
                    "offset": page.offset,
                    "length": page.length,
                })
            })
            .collect();
        let payload = serde_json::json!({
            "schema": "pagella.reverse/v1",
            "kind": "caj",
            "version": caj.version,
            "flags": caj.flags,
            "pages": toc,
            "metadata": pagella_caj::metadata_json(&caj),
            "text_length": caj.text.chars().count(),
        });
        println!(
            "{}",
            serde_json::to_string(&payload)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        );
        return Ok(EXIT_SUCCESS);
    }
    if lower.ends_with(".ofd") {
        let package = pagella_ofd::OfdPackage::parse(&data)
            .map_err(|error| CliError::Runtime(format!("OFD parse failed: {error}")))?;
        let payload = serde_json::json!({
            "schema": "pagella.reverse/v1",
            "kind": "ofd",
            "pages": package.pages.len(),
            "fonts": package.fonts.len(),
            "signatures": package.signatures.len(),
            "images": package.images.len(),
        });
        println!(
            "{}",
            serde_json::to_string(&payload)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        );
        return Ok(EXIT_SUCCESS);
    }
    let (encrypted, pages, objects, info) = match pagella_pdf::Document::open(data.clone()) {
        Ok(document) => {
            let pages = document.pages().map(|p| p.len()).unwrap_or(0);
            let objects = document.object_numbers().len();
            let info = document.encryption_info();
            (document.is_encrypted(), pages, objects, info)
        }
        Err(pagella_pdf::PdfError::Encrypted) | Err(pagella_pdf::PdfError::InvalidPassword) => {
            let info = pagella_pdf::Document::inspect_encryption(&data)
                .map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            (true, 0, 0, info)
        }
        Err(error) => return Err(CliError::Runtime(format!("{path}: {error}"))),
    };
    let encryption = info.map(|info| {
        serde_json::json!({
            "version": info.version,
            "revision": info.revision,
            "key_length": info.key_length,
            "permissions": info.permissions,
            "permission_flags": info.permission_flags(),
            "string_method": info.string_method,
            "stream_method": info.stream_method,
        })
    });
    let payload = serde_json::json!({
        "schema": "pagella.reverse/v1",
        "kind": "pdf",
        "encrypted": encrypted,
        "encryption": encryption,
        "pages": pages,
        "objects": objects,
    });
    println!(
        "{}",
        serde_json::to_string(&payload).map_err(|error| CliError::Runtime(error.to_string()))?
    );
    Ok(EXIT_SUCCESS)
}

fn run_typeset(args: &[String]) -> Result<u8, CliError> {
    let mut template: Option<String> = None;
    let mut output: Option<String> = None;
    let mut input: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--template" => {
                template = Some(option_value(args, index, "--template")?);
                index += 2;
            }
            "-o" | "--output" => {
                output = Some(option_value(args, index, "-o")?);
                index += 2;
            }
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `typeset`"
                )));
            }
            other if input.is_none() => {
                input = Some(other.to_owned());
                index += 1;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `typeset`"
                )));
            }
        }
    }
    let template_id =
        template.ok_or_else(|| CliError::Usage("`typeset` requires --template <id>".to_owned()))?;
    let input = input.ok_or_else(|| CliError::Usage("`typeset` requires <in.md>".to_owned()))?;
    let output =
        output.ok_or_else(|| CliError::Usage("`typeset` requires -o <out.pdf>".to_owned()))?;
    let kind = match template_id.as_str() {
        "gongwen-notice" => pagella_typeset::gongwen::GongwenTemplate::Notice,
        "gongwen-bulletin" => pagella_typeset::gongwen::GongwenTemplate::Bulletin,
        "gongwen-report" => pagella_typeset::gongwen::GongwenTemplate::Report,
        "gongwen-request" => pagella_typeset::gongwen::GongwenTemplate::Request,
        "gongwen-reply" => pagella_typeset::gongwen::GongwenTemplate::Reply,
        "gongwen-letter" => pagella_typeset::gongwen::GongwenTemplate::Letter,
        "gongwen-minutes" => pagella_typeset::gongwen::GongwenTemplate::Minutes,
        "gongwen-decision" => pagella_typeset::gongwen::GongwenTemplate::Decision,
        "gongwen-order" => pagella_typeset::gongwen::GongwenTemplate::Order,
        "gongwen-announcement" => pagella_typeset::gongwen::GongwenTemplate::Announcement,
        "gongwen-circular" => pagella_typeset::gongwen::GongwenTemplate::Circular,
        "gongwen-proposal" => pagella_typeset::gongwen::GongwenTemplate::Proposal,
        "gongwen-communique" => pagella_typeset::gongwen::GongwenTemplate::Communique,
        "gongwen-resolution" => pagella_typeset::gongwen::GongwenTemplate::Resolution,
        "gongwen-instruction" => pagella_typeset::gongwen::GongwenTemplate::Instruction,
        other => {
            return Err(CliError::Usage(format!(
                "unknown gongwen template `{other}`"
            )));
        }
    };
    let layout = pagella_typeset::gongwen::GongwenLayout::new(kind, 1);
    let markdown = fs::read_to_string(&input)
        .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for line in markdown.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let text = line.strip_prefix("# ").unwrap_or(line);
        let size = if line.starts_with("# ") {
            layout.title_size
        } else {
            layout.body_size
        };
        let y = layout.line_y(reading_order as usize);
        let style = pagella_ir::Style {
            font_size: size,
            ..pagella_ir::Style::default()
        };
        blocks.push(pagella_ir::Block {
            bbox: pagella_ir::Rect::new(
                layout.type_area.x,
                y - size,
                layout.type_area.width,
                size * 1.2,
            ),
            kind: pagella_ir::BlockKind::Text(text.to_owned()),
            lines: vec![pagella_ir::Line {
                bbox: pagella_ir::Rect::new(
                    layout.type_area.x,
                    y - size,
                    layout.type_area.width,
                    size * 1.2,
                ),
                baseline: y,
                glyphs: Vec::new(),
                text: text.to_owned(),
                style,
            }],
            reading_order,
        });
        reading_order += 1;
    }
    let ir = pagella_ir::Document {
        pages: vec![pagella_ir::Page {
            width: pagella_typeset::gongwen::PAGE_WIDTH_PT,
            height: pagella_typeset::gongwen::PAGE_HEIGHT_PT,
            blocks,
            reading_order: (0..reading_order).collect(),
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Md,
        losses: pagella_ir::source::ConversionLoss::default(),
    };
    const SELFHOSTED_FONT: &[u8] = include_bytes!("../../../assets/fonts/PagellaSelfhosted.ttf");
    let pdf = pagella_write::ir_to_pdf_with_font(&ir, SELFHOSTED_FONT)
        .map_err(|error| CliError::Runtime(format!("PDF writing failed: {error}")))?;
    fs::write(&output, &pdf).map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
    println!(
        "wrote {output} ({} bytes, template {})",
        pdf.len(),
        kind.id()
    );
    Ok(EXIT_SUCCESS)
}

fn run_interop(args: &[String]) -> Result<u8, CliError> {
    let matrix = args.iter().any(|a| a == "--matrix");
    let json = args.iter().any(|a| a == "--json");
    if !matrix {
        return Err(CliError::Usage(
            "usage: pagella interop --matrix [--json]".to_owned(),
        ));
    }
    // Self-hosted samples for each format (shared with `bench --suite interop`).
    let samples = pagella_interop::selfhosted_samples().map_err(CliError::Runtime)?;

    let report = pagella_interop::run_matrix(&samples);
    let report_json = report.as_json();
    if json {
        println!(
            "{}",
            serde_json::to_string(&report_json)
                .map_err(|error| CliError::Runtime(error.to_string()))?
        );
    } else {
        let sources = report.rows.len();
        let mut cells = 0usize;
        let mut passed = 0usize;
        for row in &report.rows {
            for entry in &row.targets {
                cells += 1;
                if entry.semantic_equal && entry.ssim.unwrap_or(0.0) >= 0.999 {
                    passed += 1;
                }
            }
        }
        let failed = cells.saturating_sub(passed);
        println!("interop matrix: {sources} sources, {cells} cells, {passed} pass, {failed} fail");
    }
    if report.all_pass() {
        Ok(EXIT_SUCCESS)
    } else {
        Err(CliError::Validation(
            "interop matrix has mismatches".to_owned(),
        ))
    }
}

fn run_gm(args: &[String]) -> Result<u8, CliError> {
    let Some(sub) = args.first() else {
        return Err(CliError::Usage(
            "`gm` requires a subcommand: sm3 | sm2-keygen | sm2-sign | sm2-verify | tsa-parse"
                .to_owned(),
        ));
    };
    match sub.as_str() {
        "sm3" => {
            let Some(path) = args.get(1) else {
                return Err(CliError::Usage("`gm sm3` requires <file>".to_owned()));
            };
            let data =
                fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            println!("{}", gm_hex_encode(&pagella_gm::sm3(&data)));
            Ok(EXIT_SUCCESS)
        }
        "sm2-keygen" => {
            let pair = pagella_gm::KeyPair::generate()
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let value = serde_json::json!({
                "secret": gm_hex_encode(&pair.secret),
                "public": gm_hex_encode(&pair.public.to_bytes()),
            });
            println!(
                "{}",
                serde_json::to_string(&value)
                    .map_err(|error| CliError::Runtime(error.to_string()))?
            );
            Ok(EXIT_SUCCESS)
        }
        "sm2-sign" => {
            let (Some(secret_hex), Some(path)) = (args.get(1), args.get(2)) else {
                return Err(CliError::Usage(
                    "`gm sm2-sign` requires <secret-hex> <file>".to_owned(),
                ));
            };
            let secret: [u8; 32] = gm_hex_decode(secret_hex)?
                .try_into()
                .map_err(|_| CliError::Usage("secret must be 32 bytes hex".to_owned()))?;
            let pair = pagella_gm::KeyPair::from_secret(&secret)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let data =
                fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            let signature = pagella_gm::sign(&pair, &data, pagella_gm::DEFAULT_ID)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            println!("{}", gm_hex_encode(&signature));
            Ok(EXIT_SUCCESS)
        }
        "sm2-verify" => {
            let (Some(public_hex), Some(path), Some(sig_hex)) =
                (args.get(1), args.get(2), args.get(3))
            else {
                return Err(CliError::Usage(
                    "`gm sm2-verify` requires <public-hex> <file> <signature-hex>".to_owned(),
                ));
            };
            let public_bytes = gm_hex_decode(public_hex)?;
            let public = pagella_gm::Point::from_bytes(&public_bytes)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let data =
                fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            let signature = gm_hex_decode(sig_hex)?;
            match pagella_gm::verify(public, &data, pagella_gm::DEFAULT_ID, &signature) {
                Ok(()) => {
                    println!("valid");
                    Ok(EXIT_SUCCESS)
                }
                Err(_) => Err(CliError::Validation(
                    "SM2 signature is not valid".to_owned(),
                )),
            }
        }
        "sm2-cert" => {
            let (Some(secret_hex), Some(path)) = (args.get(1), args.get(2)) else {
                return Err(CliError::Usage(
                    "`gm sm2-cert` requires <secret-hex> <cert.der>".to_owned(),
                ));
            };
            let secret: [u8; 32] = gm_hex_decode(secret_hex)?
                .try_into()
                .map_err(|_| CliError::Usage("secret must be 32 bytes hex".to_owned()))?;
            let pair = pagella_gm::KeyPair::from_secret(&secret)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let cert = pagella_gm::self_signed_certificate(&pair, 1, "Pagella SM2")
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            fs::write(path, &cert)
                .map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            println!("wrote {path} ({} bytes)", cert.len());
            Ok(EXIT_SUCCESS)
        }
        "tsa-parse" => {
            let Some(path) = args.get(1) else {
                return Err(CliError::Usage("`gm tsa-parse` requires <file>".to_owned()));
            };
            let data =
                fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            if let Ok(response) = pagella_tsa::TimeStampResp::from_der(&data) {
                let token = response.token.as_ref().map(|token| {
                    serde_json::json!({
                        "version": token.tst_info.version,
                        "gen_time": token.tst_info.gen_time,
                        "policy": gm_hex_encode(&token.tst_info.policy_oid),
                        "hash_algorithm": gm_hex_encode(&token.tst_info.message_imprint.hash_algorithm_oid),
                        "hashed_message": gm_hex_encode(&token.tst_info.message_imprint.hashed_message),
                        "nonce": token.tst_info.nonce.as_ref().map(|value| gm_hex_encode(value)),
                    })
                });
                let value = serde_json::json!({
                    "schema": "pagella.tsa/v1",
                    "kind": "response",
                    "status": response.status,
                    "token": token,
                });
                println!(
                    "{}",
                    serde_json::to_string(&value)
                        .map_err(|error| CliError::Runtime(error.to_string()))?
                );
                return Ok(EXIT_SUCCESS);
            }
            if let Ok(request) = pagella_tsa::TimeStampReq::from_der(&data) {
                let value = serde_json::json!({
                    "schema": "pagella.tsa/v1",
                    "kind": "request",
                    "version": request.version,
                    "hash_algorithm": gm_hex_encode(&request.message_imprint.hash_algorithm_oid),
                    "hashed_message": gm_hex_encode(&request.message_imprint.hashed_message),
                    "nonce": request.nonce.as_ref().map(|value| gm_hex_encode(value)),
                    "cert_req": request.cert_req,
                });
                println!(
                    "{}",
                    serde_json::to_string(&value)
                        .map_err(|error| CliError::Runtime(error.to_string()))?
                );
                return Ok(EXIT_SUCCESS);
            }
            Err(CliError::Runtime(
                "unrecognized RFC 3161 time-stamp structure".to_owned(),
            ))
        }
        other => Err(CliError::Usage(format!(
            "unknown `gm` subcommand `{other}` (expected sm3 | sm2-keygen | sm2-sign | sm2-verify | tsa-parse)"
        ))),
    }
}

fn run_ofd(args: &[String]) -> Result<u8, CliError> {
    match args.first().map(String::as_str) {
        Some("verify-sign") => {
            let Some(path) = args.get(1) else {
                return Err(CliError::Usage(
                    "`ofd verify-sign` requires <file.ofd>".to_owned(),
                ));
            };
            let data =
                fs::read(path).map_err(|error| CliError::Runtime(format!("{path}: {error}")))?;
            let package = pagella_ofd::OfdPackage::parse(&data)
                .map_err(|error| CliError::Runtime(error.to_string()))?;
            let statuses: Vec<serde_json::Value> = package
                .verify_signatures()
                .into_iter()
                .map(|(id, status)| {
                    let sig = package
                        .signatures
                        .iter()
                        .find(|entry| entry.id == id);
                    serde_json::json!({
                        "id": id,
                        "status": format!("{status:?}"),
                        "digest_method": sig.and_then(|e| e.signed_info.as_ref()).map(|i| i.digest_method.as_str()),
                        "digest_value": sig.and_then(|e| e.signed_info.as_ref()).map(|i| i.digest_value.as_str()),
                        "sign_time": sig.and_then(|e| e.signed_info.as_ref()).and_then(|i| i.sign_time.as_deref()),
                    })
                })
                .collect();
            let valid = statuses.iter().all(|entry| entry["status"] == "Valid");
            let report = serde_json::json!({
                "schema": "pagella.ofd-sign/v1",
                "valid": valid && !statuses.is_empty(),
                "signatures": statuses,
            });
            println!(
                "{}",
                serde_json::to_string(&report)
                    .map_err(|error| CliError::Runtime(error.to_string()))?
            );
            Ok(EXIT_SUCCESS)
        }
        Some("sign") => {
            let Some(input) = args.get(1) else {
                return Err(CliError::Usage(
                    "`ofd sign` requires <in.ofd>".to_owned(),
                ));
            };
            let mut output: Option<String> = None;
            let mut secret_hex: Option<String> = None;
            let mut sign_time = "2026-12-26T00:00:00Z".to_owned();
            let mut seam = false;
            let mut index = 2usize;
            while index < args.len() {
                match args[index].as_str() {
                    "-o" | "--output" => {
                        output = Some(option_value(args, index, &args[index])?);
                        index += 2;
                    }
                    "--secret" => {
                        secret_hex = Some(option_value(args, index, "--secret")?);
                        index += 2;
                    }
                    "--time" => {
                        sign_time = option_value(args, index, "--time")?;
                        index += 2;
                    }
                    "--seam" => {
                        seam = true;
                        index += 1;
                    }
                    other => {
                        return Err(CliError::Usage(format!(
                            "unexpected option `{other}` for `ofd sign`"
                        )));
                    }
                }
            }
            let output = output
                .ok_or_else(|| CliError::Usage("`ofd sign` requires -o <out.ofd>".to_owned()))?;
            let secret_hex = secret_hex
                .ok_or_else(|| CliError::Usage("`ofd sign` requires --secret <hex>".to_owned()))?;
            let data = fs::read(input)
                .map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
            let secret_bytes = gm_hex_decode(&secret_hex)?;
            let secret: [u8; 32] = secret_bytes
                .as_slice()
                .try_into()
                .map_err(|_| CliError::Usage("--secret must be 32-byte hex".to_owned()))?;
            let key = pagella_gm::KeyPair::from_secret(&secret)
                .map_err(|error| CliError::Runtime(format!("invalid SM2 secret: {error}")))?;
            let cert = pagella_gm::self_signed_certificate(&key, 1, "pagella")
                .map_err(|error| CliError::Runtime(format!("certificate failed: {error}")))?;
            let signed = if seam {
                pagella_ofd::sign_ofd_seam(&data, &cert, &secret, &sign_time)
            } else {
                pagella_ofd::sign_ofd(&data, &cert, &secret, &sign_time)
            }
            .map_err(|error| CliError::Runtime(error.to_string()))?;
            fs::write(&output, &signed)
                .map_err(|error| CliError::Runtime(format!("{output}: {error}")))?;
            println!("signed {output} ({} bytes)", signed.len());
            Ok(EXIT_SUCCESS)
        }
        _ => Err(CliError::Usage(
            "usage: pagella ofd verify-sign <file.ofd> | pagella ofd sign <in.ofd> -o <out.ofd> --secret <hex>"
                .to_owned(),
        )),
    }
}

fn run_serve(args: &[String]) -> Result<u8, CliError> {
    let mut port = 8710u16;
    let mut token: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--token" => {
                token = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--token=") => {
                token = Some(other["--token=".len()..].to_owned());
                index += 1;
            }
            "--port" => {
                let value = option_value(args, index, arg)?;
                port = value
                    .parse::<u16>()
                    .map_err(|_| CliError::Usage(format!("invalid `--port` `{value}`")))?;
                index += 2;
            }
            other if other.starts_with("--port=") => {
                let value = &other["--port=".len()..];
                port = value
                    .parse::<u16>()
                    .map_err(|_| CliError::Usage(format!("invalid `--port` `{value}`")))?;
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `serve`"
                )));
            }
            positional => {
                return Err(CliError::Usage(format!(
                    "`serve` does not accept positional argument `{positional}`"
                )));
            }
        }
    }
    println!("pagella serve listening on http://127.0.0.1:{port}");
    serve::serve_with_token(port, token).map_err(|error| CliError::Runtime(error.to_string()))?;
    Ok(EXIT_SUCCESS)
}

fn run_validate(args: &[String]) -> Result<u8, CliError> {
    let mut input: Option<String> = None;
    let mut profile = "pdfa".to_owned();
    let mut password: Option<String> = None;
    let mut json_output = false;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => {
                json_output = true;
                index += 1;
            }
            "--profile" => {
                profile = option_value(args, index, arg)?;
                index += 2;
            }
            "--password" => {
                password = Some(option_value(args, index, arg)?);
                index += 2;
            }
            other if other.starts_with("--password=") => {
                password = Some(other["--password=".len()..].to_owned());
                index += 1;
            }
            other if other.starts_with("--profile=") => {
                profile = other["--profile=".len()..].to_owned();
                index += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(CliError::Usage(format!(
                    "unexpected option `{other}` for `validate`"
                )));
            }
            positional => {
                if input.is_some() {
                    return Err(CliError::Usage(
                        "`validate` accepts exactly one input file".to_owned(),
                    ));
                }
                input = Some(positional.to_owned());
                index += 1;
            }
        }
    }
    let input =
        input.ok_or_else(|| CliError::Usage("`validate` requires an input PDF".to_owned()))?;
    let data = fs::read(&input).map_err(|error| CliError::Runtime(format!("{input}: {error}")))?;
    // OFD 1.1 structural validation (K-08).
    if profile.eq_ignore_ascii_case("ofd11") {
        let issues = pagella_ofd::validate_ofd11(&data);
        let valid = issues.is_empty();
        if json_output {
            let payload = serde_json::json!({
                "schema": "pagella.compliance/v1",
                "profile": "ofd11",
                "valid": valid,
                "issues": issues.iter().map(|issue| serde_json::json!({
                    "code": issue.code,
                    "message": issue.message,
                    "severity": "error",
                })).collect::<Vec<_>>(),
            });
            println!("{payload}");
        } else if valid {
            println!("profile: ofd11\nstatus: valid\nissues: 0");
        } else {
            for issue in &issues {
                println!("error {}: {}", issue.code, issue.message);
            }
            println!("profile: ofd11\nstatus: invalid\nissues: {}", issues.len());
        }
        return if valid {
            Ok(EXIT_SUCCESS)
        } else {
            Ok(EXIT_VALIDATION)
        };
    }
    let document = match pagella_pdf::Document::open_with_password(data, password.as_deref()) {
        Ok(document) => document,
        Err(pagella_pdf::PdfError::InvalidPassword) => {
            return Err(CliError::Runtime(
                "pagella.crypto: bad password (incorrect PDF password or unsupported encryption)"
                    .to_owned(),
            ));
        }
        Err(pagella_pdf::PdfError::Encrypted) => {
            return Err(CliError::Runtime(
                "PDF is encrypted: pass `--password <password>`".to_owned(),
            ));
        }
        Err(error) => return Err(CliError::Runtime(format!("{input}: {error}"))),
    };
    let report = pagella_write::validate_document(&document, &profile)
        .map_err(|error| CliError::Usage(error.to_string()))?;
    if json_output {
        let payload = serde_json::json!({
            "schema": "pagella.validate/v1",
            "profile": report.profile,
            "valid": report.is_valid(),
            "issues": report.issues.iter().map(|issue| serde_json::json!({
                "code": issue.code,
                "message": issue.message,
                "severity": format!("{:?}", issue.severity).to_lowercase(),
            })).collect::<Vec<_>>(),
        });
        println!("{payload}");
    } else {
        print!("{}", report.to_human());
    }
    if report.is_valid() {
        Ok(EXIT_SUCCESS)
    } else {
        Ok(EXIT_VALIDATION)
    }
}

fn run_bench(args: &[String]) -> Result<u8, CliError> {
    let mut suite: Option<String> = None;
    let mut mode = OutputMode::Human;
    let mut list = false;
    let mut index = 0usize;

    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--list" => {
                list = true;
                index += 1;
            }
            "--json" => {
                mode = OutputMode::Json;
                index += 1;
            }
            "--pretty" => {
                mode = OutputMode::Pretty;
                index += 1;
            }
            "--suite" => {
                let value = args.get(index + 1).ok_or_else(|| {
                    CliError::Usage("option `--suite` requires a value".to_owned())
                })?;
                suite = Some(value.clone());
                index += 2;
            }
            other if other.starts_with("--suite=") => {
                suite = Some(other["--suite=".len()..].to_owned());
                index += 1;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `bench`"
                )));
            }
        }
    }

    if list {
        for name in pagella_bench::suite_names() {
            println!("{name}");
        }
        return Ok(EXIT_SUCCESS);
    }

    let suite =
        suite.ok_or_else(|| CliError::Usage("`bench` requires `--suite <name>`".to_owned()))?;
    let report =
        pagella_bench::run_suite(&suite).map_err(|error| CliError::Usage(error.to_string()))?;

    match mode {
        OutputMode::Human => print!("{}", report.to_human()),
        OutputMode::Json => println!("{}", report.to_json_string()),
        OutputMode::Pretty => println!("{}", report.to_pretty_json()),
    }
    if report.cases.iter().all(|case| case.passed) {
        Ok(EXIT_SUCCESS)
    } else {
        Err(CliError::Validation(
            "benchmark suite reported failing cases".to_owned(),
        ))
    }
}

fn run_oracle(args: &[String]) -> Result<u8, CliError> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(CliError::Usage("`oracle` requires an action".to_owned()));
    };
    let mut json = false;
    let mut suite: Option<String> = None;
    let mut case: Option<String> = None;
    let mut manifest = PathBuf::from("corpus/oracle/manifest.json");
    let mut corpus = PathBuf::from("corpus");
    let mut script: Option<PathBuf> = None;
    let mut baseline: Option<PathBuf> = None;
    let mut kind: Option<String> = None;
    let mut golden: Option<PathBuf> = None;
    let mut actual: Option<PathBuf> = None;
    let mut cases: Option<PathBuf> = None;
    let mut adapter: Option<PathBuf> = None;
    let mut index = 1usize;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => {
                json = true;
                index += 1;
            }
            "--suite" => {
                suite = Some(option_value(args, index, "--suite")?);
                index += 2;
            }
            "--cases" => {
                cases = Some(PathBuf::from(option_value(args, index, "--cases")?));
                index += 2;
            }
            "--adapter" => {
                adapter = Some(PathBuf::from(option_value(args, index, "--adapter")?));
                index += 2;
            }
            "--case" => {
                case = Some(option_value(args, index, "--case")?);
                index += 2;
            }
            "--manifest" => {
                manifest = PathBuf::from(option_value(args, index, "--manifest")?);
                index += 2;
            }
            "--corpus" => {
                corpus = PathBuf::from(option_value(args, index, "--corpus")?);
                index += 2;
            }
            "--script" => {
                script = Some(PathBuf::from(option_value(args, index, "--script")?));
                index += 2;
            }
            "--baseline" => {
                baseline = Some(PathBuf::from(option_value(args, index, "--baseline")?));
                index += 2;
            }
            "--kind" => {
                kind = Some(option_value(args, index, "--kind")?);
                index += 2;
            }
            "--golden" => {
                golden = Some(PathBuf::from(option_value(args, index, "--golden")?));
                index += 2;
            }
            "--actual" => {
                actual = Some(PathBuf::from(option_value(args, index, "--actual")?));
                index += 2;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `oracle {action}`"
                )));
            }
        }
    }
    match action {
        "diff" => {
            let kind = kind.ok_or_else(|| {
                CliError::Usage("`oracle diff` requires `--kind <docx|xlsx|pptx>`".to_owned())
            })?;
            let golden = golden.ok_or_else(|| {
                CliError::Usage("`oracle diff` requires `--golden <file>`".to_owned())
            })?;
            let actual = actual.ok_or_else(|| {
                CliError::Usage("`oracle diff` requires `--actual <file>`".to_owned())
            })?;
            let golden_data = fs::read(&golden)
                .map_err(|error| CliError::Runtime(format!("{}: {error}", golden.display())))?;
            let actual_data = fs::read(&actual)
                .map_err(|error| CliError::Runtime(format!("{}: {error}", actual.display())))?;
            let golden_json: serde_json::Value = serde_json::from_slice(&golden_data)
                .map_err(|error| CliError::Runtime(format!("{}: {error}", golden.display())))?;
            let actual_json: serde_json::Value = serde_json::from_slice(&actual_data)
                .map_err(|error| CliError::Runtime(format!("{}: {error}", actual.display())))?;
            let report = pagella_oracle::diff::diff_report(&kind, &golden_json, &actual_json)
                .map_err(|error| CliError::Usage(error.to_string()))?;
            if json {
                println!("{}", report);
            } else {
                println!(
                    "{}",
                    pagella_oracle::diff::score_row(&report)
                        .map_err(|error| CliError::Runtime(error.to_string()))?
                );
            }
            Ok(EXIT_SUCCESS)
        }
        "list" => {
            for name in pagella_oracle::suite_names() {
                println!("{name}");
            }
            Ok(EXIT_SUCCESS)
        }
        "run" => {
            let suite = suite.ok_or_else(|| {
                CliError::Usage("`oracle run` requires `--suite <name>`".to_owned())
            })?;
            let external_mode = cases.is_some() || adapter.is_some();
            let reports = if external_mode {
                if script.is_some() {
                    return Err(CliError::Usage(
                        "use either `--script` (office) or `--cases/--adapter/--golden`".to_owned(),
                    ));
                }
                let cases = cases.ok_or_else(|| {
                    CliError::Usage(
                        "`oracle run` with `--adapter` requires `--cases <dir>`".to_owned(),
                    )
                })?;
                let adapter = adapter.ok_or_else(|| {
                    CliError::Usage(
                        "`oracle run` with `--cases` requires `--adapter <script>`".to_owned(),
                    )
                })?;
                let golden = golden.ok_or_else(|| {
                    CliError::Usage(
                        "`oracle run` with `--cases/--adapter` requires `--golden <dir>`"
                            .to_owned(),
                    )
                })?;
                pagella_oracle::adapters::run_external_suite(&suite, &cases, &adapter, &golden)
                    .map_err(|error| CliError::Runtime(error.to_string()))?
            } else if let Some(script) = &script {
                if suite != "office" {
                    return Err(CliError::Usage(
                        "`--script` is only valid for the office suite".to_owned(),
                    ));
                }
                pagella_oracle::adapters::run_office_suite_with_script(&corpus, script)
                    .map_err(|error| CliError::Runtime(error.to_string()))?
            } else {
                if golden.is_some() {
                    return Err(CliError::Usage(
                        "`oracle run --golden` requires `--cases` and `--adapter`".to_owned(),
                    ));
                }
                pagella_oracle::run_suite_with_root(&suite, &corpus)
                    .map_err(|error| CliError::Usage(error.to_string()))?
            };
            if json {
                let values: Vec<_> = reports
                    .iter()
                    .map(pagella_oracle::Report::to_json)
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string(&values).expect("serialize reports")
                );
            } else {
                for report in &reports {
                    println!("{} {} {}", report.case_id, report.verdict, report.suite);
                }
            }
            if reports.iter().all(|report| report.verdict == "pass") {
                Ok(EXIT_SUCCESS)
            } else {
                Ok(EXIT_VALIDATION)
            }
        }
        "baseline" => {
            let path = baseline.ok_or_else(|| {
                CliError::Usage("`oracle baseline` requires `--baseline <file>`".to_owned())
            })?;
            let text = fs::read_to_string(&path).map_err(|error| {
                CliError::Runtime(format!("failed to read `{}`: {error}", path.display()))
            })?;
            let rows = pagella_oracle::baseline::read_baseline(&text)
                .map_err(|error| CliError::Usage(error.to_string()))?;
            print!(
                "{}",
                pagella_oracle::baseline::render_baseline_markdown(&rows)
            );
            Ok(EXIT_SUCCESS)
        }
        "verify" => {
            let case = case.ok_or_else(|| {
                CliError::Usage("`oracle verify` requires `--case <sha>`".to_owned())
            })?;
            let report = pagella_oracle::verify_case(&manifest, &case)
                .map_err(|error| CliError::Usage(error.to_string()))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&report.to_json()).expect("serialize report")
                );
            } else {
                println!("{} {} {}", report.case_id, report.verdict, report.sha256);
            }
            Ok(EXIT_SUCCESS)
        }
        other => Err(CliError::Usage(format!("unknown oracle action `{other}`"))),
    }
}

fn run(args: &[String]) -> Result<u8, CliError> {
    let Some(first) = args.first() else {
        print!("{}", top_level_help(VERSION));
        return Ok(EXIT_SUCCESS);
    };

    match first.as_str() {
        "--version" | "-V" => {
            println!("pagella {VERSION}");
            Ok(EXIT_SUCCESS)
        }
        "--help" | "-h" => {
            print!("{}", top_level_help(VERSION));
            Ok(EXIT_SUCCESS)
        }
        "help" => {
            if let Some(name) = args.get(1) {
                let spec = find_command(name)
                    .ok_or_else(|| CliError::Usage(format!("unknown command `{name}`")))?;
                print!("{}", command_help(spec));
            } else {
                print!("{}", top_level_help(VERSION));
            }
            Ok(EXIT_SUCCESS)
        }
        name => {
            let spec = find_command(name)
                .ok_or_else(|| CliError::Usage(format!("unknown command `{name}`")))?;
            let rest = &args[1..];
            if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
                print!("{}", command_help(spec));
                return Ok(EXIT_SUCCESS);
            }
            if name == "bench" {
                return run_bench(rest);
            }
            if name == "oracle" {
                return run_oracle(rest);
            }
            if name == "render" {
                return run_render(rest);
            }
            if name == "diff" {
                return run_diff(rest);
            }
            if name == "info" {
                return run_info(rest);
            }
            if name == "edit" {
                return run_edit(rest);
            }
            if name == "merge" {
                return run_merge(rest);
            }
            if name == "split" {
                return run_split(rest);
            }
            if name == "sbom" {
                return run_sbom(rest);
            }
            if name == "gm" {
                return run_gm(rest);
            }
            if name == "interop" {
                return run_interop(rest);
            }
            if name == "typeset" {
                return run_typeset(rest);
            }
            if name == "reverse" {
                return run_reverse(rest);
            }
            if name == "invoice" {
                return run_invoice(rest);
            }
            if name == "license" {
                return run_license(rest);
            }
            if name == "ofd" {
                return run_ofd(rest);
            }
            if name == "serve" {
                return run_serve(rest);
            }
            if name == "tag" {
                return run_tag(rest);
            }
            if name == "forms" {
                return run_forms(rest);
            }
            if name == "validate" {
                return run_validate(rest);
            }
            if name == "convert" {
                return run_convert_entry(rest);
            }
            if name == "math" {
                return run_math(rest);
            }
            if name == "models" {
                return run_models(rest);
            }
            if name == "ocr" {
                return run_ocr(rest);
            }
            if name == "sign" {
                return run_sign(rest);
            }
            if name == "text" {
                return run_text(rest);
            }
            Err(CliError::Runtime(format!(
                "`{name}` is not implemented yet (planned for {})",
                spec.milestone
            )))
        }
    }
}

/// JSON error payload used when the invocation carries `--json`.
///
/// Shape: `{"error":{"code":"E<exit>","message":"...","file":null}}`.
fn json_error_payload(error: &CliError) -> serde_json::Value {
    serde_json::json!({
        "error": {
            "code": format!("E{}", error.code()),
            "message": error.to_string(),
            "file": serde_json::Value::Null,
        }
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            if args.iter().any(|arg| arg == "--json") {
                if let Ok(text) = serde_json::to_string(&json_error_payload(&error)) {
                    println!("{text}");
                }
                return ExitCode::from(error.code());
            }
            eprintln!("error: {error}");
            if matches!(error, CliError::Usage(_)) {
                eprintln!();
                eprint!("{}", top_level_help(VERSION));
            }
            ExitCode::from(error.code())
        }
    }
}

#[cfg(test)]
mod cli_helper_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_jpeg_quality_valid_and_invalid() {
        assert_eq!(parse_jpeg_quality("75").unwrap(), 75);
        assert_eq!(parse_jpeg_quality("1").unwrap(), 1);
        assert_eq!(parse_jpeg_quality("100").unwrap(), 100);
        assert!(parse_jpeg_quality("0").is_err());
        assert!(parse_jpeg_quality("101").is_err());
        assert!(parse_jpeg_quality("abc").is_err());
        assert!(parse_jpeg_quality("").is_err());
    }

    #[test]
    fn option_value_present_and_missing() {
        let args: Vec<String> = vec!["-o".into(), "out.pdf".into()];
        assert_eq!(option_value(&args, 0, "-o").unwrap(), "out.pdf");
        let args: Vec<String> = vec!["-o".into()];
        assert!(option_value(&args, 0, "-o").is_err());
    }

    #[test]
    fn parse_page_ranges_variants() {
        // Single page.
        assert_eq!(parse_page_ranges("1").unwrap(), vec![(1, 1)]);
        // Range.
        assert_eq!(parse_page_ranges("2-5").unwrap(), vec![(2, 5)]);
        // Multiple.
        assert_eq!(
            parse_page_ranges("1,3-5,10").unwrap(),
            vec![(1, 1), (3, 5), (10, 10)]
        );
        // Whitespace.
        assert_eq!(
            parse_page_ranges(" 1 , 2-3 ").unwrap(),
            vec![(1, 1), (2, 3)]
        );
        // Errors.
        assert!(parse_page_ranges("").is_err());
        assert!(parse_page_ranges("1,2,").is_err());
        assert!(parse_page_ranges("0").is_err());
        assert!(parse_page_ranges("5-2").is_err());
        assert!(parse_page_ranges("2-0").is_err());
        assert!(parse_page_ranges("abc").is_err());
    }

    #[test]
    fn json_page_variants() {
        assert_eq!(json_page(Some(&json!(3)), "page").unwrap(), 2);
        assert_eq!(json_page(Some(&json!(1)), "page").unwrap(), 0);
        assert!(json_page(Some(&json!(0)), "page").is_err());
        assert!(json_page(Some(&json!(-1)), "page").is_err());
        assert!(json_page(None, "page").is_err());
        assert!(json_page(Some(&json!("x")), "page").is_err());
    }

    #[test]
    fn json_numbers_variants() {
        assert_eq!(
            json_numbers::<3>(Some(&json!([1.0, 2.5, 3.0])), "bbox").unwrap(),
            [1.0, 2.5, 3.0]
        );
        // Wrong length.
        assert!(json_numbers::<3>(Some(&json!([1.0, 2.0])), "bbox").is_err());
        // Non-finite: build a JSON null (as_f64 returns None for null).
        let null_arr = json!([serde_json::Value::Null]);
        assert!(json_numbers::<1>(Some(&null_arr), "n").is_err());
        // None.
        assert!(json_numbers::<2>(None, "n").is_err());
        // Non-array.
        assert!(json_numbers::<2>(Some(&json!(5.0)), "n").is_err());
    }

    #[test]
    fn gm_hex_roundtrip() {
        let bytes = vec![0xde, 0xad, 0xbe, 0xef, 0x00, 0xff];
        let hex = gm_hex_encode(&bytes);
        assert_eq!(hex, "deadbeef00ff");
        assert_eq!(gm_hex_decode(&hex).unwrap(), bytes);
        // Odd length.
        assert!(gm_hex_decode("abc").is_err());
        // Invalid hex.
        assert!(gm_hex_decode("zz").is_err());
        // Whitespace.
        assert_eq!(gm_hex_decode(" dead ").unwrap(), vec![0xde, 0xad]);
    }

    #[test]
    fn parse_ocr_bbox_valid_and_invalid() {
        let rect = parse_ocr_bbox(Some(&json!([10.0, 20.0, 100.0, 50.0])), "bbox").unwrap();
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (10.0, 20.0, 100.0, 50.0)
        );
        assert!(parse_ocr_bbox(None, "bbox").is_err());
        assert!(parse_ocr_bbox(Some(&json!([1.0, 2.0])), "bbox").is_err());
    }

    #[test]
    fn parse_ocr_pages_single_and_array() {
        // Single page object.
        let page = json!({
            "width": 200.0,
            "height": 300.0,
            "blocks": [
                {
                    "bbox": [10.0, 10.0, 100.0, 50.0],
                    "kind": "text",
                    "lines": [
                        {
                            "bbox": [10.0, 10.0, 100.0, 50.0],
                            "text": "Hello"
                        }
                    ]
                }
            ]
        });
        let pages = parse_ocr_pages(&page).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].width, 200.0);

        // Array of pages.
        let arr = json!([page.clone(), page]);
        let pages = parse_ocr_pages(&arr).unwrap();
        assert_eq!(pages.len(), 2);

        // Invalid: a number.
        assert!(parse_ocr_pages(&json!(42)).is_err());
    }

    #[test]
    fn plain_text_to_ir_skips_blank_lines() {
        let doc = plain_text_to_ir("Hello\n\nWorld\n");
        assert_eq!(doc.pages[0].blocks.len(), 2);
        assert_eq!(
            doc.pages[0].blocks[0].kind,
            pagella_ir::BlockKind::Text("Hello".into())
        );
        assert_eq!(
            doc.pages[0].blocks[1].kind,
            pagella_ir::BlockKind::Text("World".into())
        );
        // Empty text.
        let empty = plain_text_to_ir("");
        assert!(empty.pages[0].blocks.is_empty());
    }

    #[test]
    fn run_dispatches_unknown_command() {
        let args: Vec<String> = vec!["nonexistent_cmd".into()];
        let result = run(&args);
        assert!(result.is_err());
    }

    #[test]
    fn run_version_and_help() {
        // --version
        let args: Vec<String> = vec!["--version".into()];
        assert_eq!(run(&args).unwrap(), 0);
        // -h
        let args: Vec<String> = vec!["-h".into()];
        assert_eq!(run(&args).unwrap(), 0);
        // No args (prints help).
        let args: Vec<String> = vec![];
        assert_eq!(run(&args).unwrap(), 0);
    }

    #[test]
    fn run_help_subcommand() {
        let args: Vec<String> = vec!["help".into()];
        assert_eq!(run(&args).unwrap(), 0);
        let args: Vec<String> = vec!["help".into(), "render".into()];
        assert_eq!(run(&args).unwrap(), 0);
        let args: Vec<String> = vec!["help".into(), "bogus".into()];
        assert!(run(&args).is_err());
    }

    #[test]
    fn run_subcommand_help_flags() {
        for cmd in [
            "render", "convert", "ocr", "edit", "sign", "validate", "merge", "split",
        ] {
            let args: Vec<String> = vec![cmd.into(), "--help".into()];
            assert_eq!(run(&args).unwrap(), 0, "`{cmd} --help`");
        }
    }
}
