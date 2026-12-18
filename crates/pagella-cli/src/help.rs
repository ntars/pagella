//! Help text and the command metadata table.

/// Metadata for one subcommand.
pub struct CommandSpec {
    /// Subcommand name.
    pub name: &'static str,
    /// One-line usage synopsis.
    pub usage: &'static str,
    /// Short description.
    pub summary: &'static str,
    /// Milestone in which the real implementation lands.
    pub milestone: &'static str,
    /// Option documentation lines: `(flag, description)`.
    pub options: &'static [(&'static str, &'static str)],
}

/// Every subcommand in the target CLI surface.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "render",
        usage: "pagella render <in.pdf> -o <out-dir> [--dpi <n>] [--page <n>] [--password <pw>]",
        summary: "Rasterize PDF pages to images.",
        milestone: "M1",
        options: &[
            ("-o, --output <dir>", "Output directory for page images."),
            ("--dpi <n>", "Rasterization resolution (default 150)."),
            ("--page <n>", "Render only the 1-based page number <n>."),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
    },
    CommandSpec {
        name: "diff",
        usage: "pagella diff <reference.png> <actual.png> [--threshold <n>] [--min-ssim <x>]",
        summary: "Compare two rendered PNG images (SSIM and pixel difference).",
        milestone: "M1",
        options: &[
            (
                "--threshold <n>",
                "Per-channel difference threshold (default 16).",
            ),
            (
                "--min-ssim <x>",
                "Fail with exit code 3 when SSIM is below <x>.",
            ),
        ],
    },
    CommandSpec {
        name: "convert",
        usage: "pagella convert <in> -o <out.pdf>",
        summary: "Convert DOCX / EPUB / OFD / scanned input to PDF.",
        milestone: "M3",
        options: &[
            ("-o, --output <file>", "Output file."),
            ("--lang <tag>", "OCR language hint (M5)."),
        ],
    },
    CommandSpec {
        name: "ocr",
        usage: "pagella ocr <scan.pdf> -o <out.md> [--lang <tag>]",
        summary: "Run layout analysis and OCR on scanned documents.",
        milestone: "M5",
        options: &[
            ("-o, --output <file>", "Output file."),
            ("--lang <tag>", "Language hint, e.g. zh or en."),
        ],
    },
    CommandSpec {
        name: "edit",
        usage: "pagella edit <in.pdf> --ops <edit.json> -o <out.pdf>",
        summary: "Apply structured edits to a PDF and save the result.",
        milestone: "M2",
        options: &[
            ("--ops <file>", "Edit operations as JSON."),
            ("-o, --output <file>", "Output file."),
            ("--reflow <mode>", "Reflow mode (default off)."),
        ],
    },
    CommandSpec {
        name: "sign",
        usage: "pagella sign <in.pdf> --cert <key.p12> -o <out.pdf>",
        summary: "Apply a PAdES digital signature.",
        milestone: "M2",
        options: &[
            ("--cert <file>", "PKCS#12 certificate bundle."),
            ("-o, --output <file>", "Output file."),
            ("--visible", "Add a visible signature widget."),
        ],
    },
    CommandSpec {
        name: "validate",
        usage: "pagella validate <in.pdf> --profile <pdfa|pdfua|signature>",
        summary: "Validate a document against a conformance profile.",
        milestone: "M2",
        options: &[("--profile <name>", "Conformance profile to check.")],
    },
    CommandSpec {
        name: "merge",
        usage: "pagella merge <a.pdf> <b.pdf> ... -o <out.pdf>",
        summary: "Merge several PDFs into one.",
        milestone: "M2",
        options: &[("-o, --output <file>", "Output file.")],
    },
    CommandSpec {
        name: "split",
        usage: "pagella split <in.pdf> --pages <range> -o <out-dir>",
        summary: "Split a PDF into page ranges.",
        milestone: "M2",
        options: &[
            ("--pages <range>", "Page range, e.g. 1-3,5."),
            ("-o, --output <dir>", "Output directory."),
        ],
    },
    CommandSpec {
        name: "models",
        usage: "pagella models pull <name>",
        summary: "Manage local OCR / layout model weights.",
        milestone: "M5",
        options: &[("pull <name>", "Download and verify a model by name.")],
    },
    CommandSpec {
        name: "bench",
        usage: "pagella bench --suite <name> [--json]",
        summary: "Run a benchmark suite and print metrics.",
        milestone: "M0",
        options: &[
            ("--suite <name>", "Suite to run (see --list)."),
            ("--json", "Emit one-line JSON on stdout."),
            ("--pretty", "Emit pretty-printed JSON on stdout."),
            ("--list", "List registered suites."),
        ],
    },
    CommandSpec {
        name: "serve",
        usage: "pagella serve [--port <port>]",
        summary: "Start the optional local HTTP/JSON service.",
        milestone: "M6+",
        options: &[("--port <port>", "Local port (default 8710).")],
    },
];

/// Looks up a command specification by name.
#[must_use]
pub fn find_command(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|command| command.name == name)
}

/// Renders the top-level help text.
#[must_use]
pub fn top_level_help(version: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(out, "pagella {version}");
    let _ = writeln!(
        out,
        "Document engine: CJK-first typesetting, PDF write/edit, document AI."
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "USAGE:");
    let _ = writeln!(out, "    pagella <command> [options]");
    let _ = writeln!(out, "    pagella --version | --help");
    let _ = writeln!(out);
    let _ = writeln!(out, "COMMANDS:");
    for command in COMMANDS {
        let _ = writeln!(out, "    {:<9} {}", command.name, command.summary);
    }
    let _ = writeln!(out, "    {:<9} Print help for a command.", "help");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Run `pagella <command> --help` for command-specific options."
    );
    out
}

/// Renders help for a single command.
#[must_use]
pub fn command_help(command: &CommandSpec) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(out, "{} — {}", command.name, command.summary);
    let _ = writeln!(out);
    let _ = writeln!(out, "USAGE:");
    let _ = writeln!(out, "    {}", command.usage);
    if !command.options.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "OPTIONS:");
        for (flag, description) in command.options {
            let _ = writeln!(out, "    {:<24} {}", flag, description);
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "STATUS:");
    let _ = writeln!(
        out,
        "    Implemented in {}; this build ships the M0 skeleton.",
        command.milestone
    );
    out
}
