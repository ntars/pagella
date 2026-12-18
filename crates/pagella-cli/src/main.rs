//! The `pagella` command-line binary — M0 skeleton.

mod error;
mod help;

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
    let mut index = 0usize;

    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "-o" | "--output" => {
                output = Some(option_value(args, index, arg)?);
                index += 2;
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
                "incorrect PDF password (or unsupported encryption)".to_owned(),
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
        let png = pagella_render::png::encode_rgb(image.width, image.height, &image.rgb);
        if std::env::var_os("PAGELLA_PROFILE").is_some() {
            eprintln!(
                "profile png_encode={:.1}ms",
                encode_start.elapsed().as_secs_f64() * 1000.0
            );
        }
        let path: PathBuf = out_dir.join(format!("page-{number:04}.png"));
        fs::write(&path, png).map_err(|error| {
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

fn run_diff(args: &[String]) -> Result<u8, CliError> {
    let mut paths: Vec<String> = Vec::new();
    let mut threshold: u8 = 16;
    let mut min_ssim: Option<f64> = None;
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--threshold" => {
                let value = option_value(args, index, arg)?;
                threshold = value.parse().map_err(|_| {
                    CliError::Usage(format!("invalid `--threshold` value `{value}`"))
                })?;
                index += 2;
            }
            "--min-ssim" => {
                let value = option_value(args, index, arg)?;
                min_ssim = Some(value.parse().map_err(|_| {
                    CliError::Usage(format!("invalid `--min-ssim` value `{value}`"))
                })?);
                index += 2;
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
    println!(
        "size={}x{} ssim={:.6} mean_abs_diff={:.3} changed_pixels={:.6} threshold={threshold}",
        stats.width, stats.height, stats.ssim, stats.mean_abs_diff, stats.changed_ratio
    );
    if let Some(minimum) = min_ssim {
        if stats.ssim < minimum {
            return Ok(EXIT_VALIDATION);
        }
    }
    Ok(EXIT_SUCCESS)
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
            if name == "render" {
                return run_render(rest);
            }
            if name == "diff" {
                return run_diff(rest);
            }
            Err(CliError::Runtime(format!(
                "`{name}` is not implemented yet (planned for {}); this build ships the M0 skeleton",
                spec.milestone
            )))
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("error: {error}");
            if matches!(error, CliError::Usage(_)) {
                eprintln!();
                eprint!("{}", top_level_help(VERSION));
            }
            ExitCode::from(error.code())
        }
    }
}
