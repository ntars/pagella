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
    /// At least two real usage examples.
    pub examples: &'static [&'static str],
}

/// Every subcommand in the target CLI surface.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "render",
        usage: "pagella render <in.pdf> -o <out-dir> [--dpi <n>] [--page <n>] [--format png|jpeg|raw|cmyk] [--halftone <cell>,<angle>] [--quality <1-100>] [--password <pw>]",
        summary: "Rasterize PDF pages to images.",
        milestone: "M1",
        options: &[
            ("-o, --output <dir>", "Output directory for page images."),
            ("--dpi <n>", "Rasterization resolution (default 150)."),
            ("--page <n>", "Render only the 1-based page number <n>."),
            (
                "--format <fmt>",
                "Output format: png (default), jpeg (.jpg), raw 8-bit RGB (.rgb), or cmyk 4-channel.",
            ),
            (
                "--halftone <cell>,<angle>",
                "Apply AM halftone screening (cell size px, screen angle degrees).",
            ),
            (
                "--quality <1-100>",
                "JPEG quality for `--format jpeg` (default 85).",
            ),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
        examples: &[
            "pagella render input.pdf -o pages/ --dpi 150",
            "pagella render input.pdf -o page-1/ --page 1 --format jpeg --quality 85",
        ],
    },
    CommandSpec {
        name: "info",
        usage: "pagella info <in.pdf> [--json] [--password <pw>]",
        summary: "Print PDF version, page geometry, encryption and info metadata.",
        milestone: "M1",
        options: &[
            ("--json", "Emit a pagella.info/v1 JSON report."),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
        examples: &[
            "pagella info input.pdf --json",
            "pagella info input.pdf --password secret",
        ],
    },
    CommandSpec {
        name: "text",
        usage: "pagella text <in.pdf> [--page <n>] [--json] [--password <pw>]",
        summary: "Extract text runs with page-space coordinates.",
        milestone: "M2",
        options: &[
            ("--page <n>", "Extract only the 1-based page number <n>."),
            (
                "--json",
                "Emit pagella.text/v1 JSON with spans and coordinates.",
            ),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
        examples: &[
            "pagella text input.pdf --json",
            "pagella text input.pdf --page 2 --json",
        ],
    },
    CommandSpec {
        name: "diff",
        usage: "pagella diff <reference.png> <actual.png> [--threshold <n>] [--min-ssim <x>] [--regions] [--region-gap <n>] [--heatmap] [--mask <out.png>] [--json]",
        summary: "Compare two rendered PNG images (SSIM and pixel difference).",
        milestone: "M1",
        options: &[
            (
                "--threshold <n>",
                "Per-channel difference threshold (default 16).",
            ),
            (
                "--regions",
                "Print changed-pixel bounding-box regions (merge gap 4 by default).",
            ),
            (
                "--region-gap <n>",
                "Merge gap in pixels for --regions (default 4).",
            ),
            (
                "--heatmap",
                "Print an 8x8-cell ASCII heatmap of changed pixels.",
            ),
            (
                "--mask <out.png>",
                "Write a difference mask PNG (changed pixels in red).",
            ),
            (
                "--json",
                "Emit a pagella.diff/v1 JSON report including regions and heatmap.",
            ),
            (
                "--min-ssim <x>",
                "Fail with exit code 3 when SSIM is below <x>.",
            ),
        ],
        examples: &[
            "pagella diff a.png b.png --json",
            "pagella diff a.png b.png --regions --heatmap --mask diff.png",
        ],
    },
    CommandSpec {
        name: "convert",
        usage: "pagella convert <in> -o <out...> | pagella convert <in1> [in2 ...] -o <out-dir> [--jobs <n>] | pagella convert --list [--json]",
        summary: "Convert DOCX / XLSX / PPTX / XLS / DOC / PPT / EPUB / OFD / UOF / WPS / CEB / SEP / CAJ input to PDF, DOCX, PPTX, EPUB, OFD, UOF or WPS/ET/DPS.",
        milestone: "M3",
        options: &[
            ("-o, --output <file>", "Output file."),
            ("--lang <tag>", "OCR language hint (M5)."),
            (
                "--font <ttf|otf>",
                "Embed a caller-supplied TrueType/OpenType font when writing PDF.",
            ),
            (
                "--list [--json]",
                "Print the supported input/output format matrix.",
            ),
        ],
        examples: &[
            "pagella convert input.docx -o out.pdf",
            "pagella convert in.pdf -o out.docx",
        ],
    },
    CommandSpec {
        name: "math",
        usage: "pagella math <expr> -o <out.pdf> [--math latex|omml]",
        summary: "Typeset a LaTeX or OMML formula and write a PDF.",
        milestone: "M4",
        options: &[
            ("-o, --output <file>", "Output PDF file."),
            (
                "--math <mode>",
                "Formula input syntax: latex (default) or omml.",
            ),
        ],
        examples: &[
            "pagella math \"\\frac{a}{b}\" -o formula.pdf --math latex",
            "pagella math \"<mrow>...</mrow>\" -o formula.pdf --math omml",
        ],
    },
    CommandSpec {
        name: "ocr",
        usage: "pagella ocr <scan.pdf|scan.png|ocr.json> -o <out.md> [--lang <tag>] [--coordinates] [--vertical] [--json]",
        summary: "Run layout analysis and OCR on scanned documents.",
        milestone: "M5",
        options: &[
            ("-o, --output <file>", "Markdown or JSON output file."),
            ("--lang <tag>", "Language hint, e.g. zh or en."),
            (
                "--coordinates",
                "Include HTML bbox comments in Markdown output.",
            ),
            (
                "--vertical",
                "Recognize vertical right-to-left columns on scanned images.",
            ),
            (
                "--json",
                "Write a pagella.ocr/v1 JSON document instead of Markdown.",
            ),
        ],
        examples: &[
            "pagella ocr scan.png -o out.md",
            "pagella ocr scan.png -o out.json --json --coordinates",
        ],
    },
    CommandSpec {
        name: "edit",
        usage: "pagella edit <in.pdf> --ops <edit.json> -o <out.pdf> [--password <pw>]",
        summary: "Apply structured edits to a PDF and save the result.",
        milestone: "M2",
        options: &[
            ("--password <pw>", "Password for encrypted PDFs."),
            (
                "--ops <file>",
                "Edit operations as JSON (info, remove_info, xmp, remove_xmp, rotate, pages, form, insert, annotations, text_block, replace_text, remove_text, image, attach, detach).",
            ),
            ("-o, --output <file>", "Output file."),
            (
                "--reflow <mode>",
                "Replacement handling: off (default), error, shrink, or wrap (multi-line reflow).",
            ),
        ],
        examples: &[
            "pagella edit in.pdf --ops ops.json -o out.pdf",
            "pagella edit in.pdf --ops ops.json -o out.pdf --reflow shrink",
        ],
    },
    CommandSpec {
        name: "sign",
        usage: "pagella sign <in.pdf> --cert <cert> --key <key> [--digest sha256|sha512] [--pss] [--gm] [--ecdsa] [--timestamp <resp.der>] [--password <pw>] -o <out.pdf>",
        summary: "Apply a PAdES digital signature.",
        milestone: "M2",
        options: &[
            ("--password <pw>", "Password for encrypted PDFs."),
            ("--cert <file>", "PEM/DER certificate."),
            (
                "--key <file>",
                "PEM/DER RSA private key, or SM2 secret (32 bytes or hex) with --gm.",
            ),
            (
                "--gm",
                "Use SM2/SM3 GM CMS signing (key is 32-byte or 64-hex SM2 secret).",
            ),
            ("-o, --output <file>", "Output file."),
            ("--visible", "Add a visible signature widget."),
            (
                "--timestamp <file>",
                "Embed an RFC 3161 TimeStampResp DER into /DSS /VRI.",
            ),
            (
                "--digest <name>",
                "CMS digest algorithm: sha256 or sha512 (default sha256).",
            ),
        ],
        examples: &[
            "pagella sign in.pdf --cert cert.pem --key key.pem -o signed.pdf",
            "pagella sign in.pdf --cert cert.pem --key key.pem --timestamp ts.der -o signed.pdf",
        ],
    },
    CommandSpec {
        name: "tag",
        usage: "pagella tag <in.pdf> -o <out.pdf> [--lang <tag>] [--line-tolerance <pt>] [--password <pw>]",
        summary: "Add a PDF/UA structure tree and accessibility entries.",
        milestone: "M6+",
        options: &[
            ("-o, --output <file>", "Output file."),
            ("--lang <tag>", "Document language (default zh-CN)."),
            (
                "--line-tolerance <pt>",
                "Y tolerance for grouping text lines (default 4).",
            ),
        ],
        examples: &[
            "pagella tag in.pdf -o tagged.pdf --lang zh-CN",
            "pagella tag in.pdf -o tagged.pdf --line-tolerance 4",
        ],
    },
    CommandSpec {
        name: "forms",
        usage: "pagella forms list <in.pdf> [--json] [--password <pw>] | pagella forms fill <in.pdf> --set <name>=<value>... -o <out.pdf>",
        summary: "List or fill AcroForm fields (Tx/Btn/Ch).",
        milestone: "M2",
        options: &[
            ("list", "List terminal fields (name, type, value)."),
            ("fill", "Fill fields by name and write a new PDF."),
            ("--set <name>=<value>", "Field value to set (repeatable)."),
            ("-o, --output <file>", "Output PDF for `fill`."),
            ("--json", "Emit a pagella.forms/v1 JSON report for `list`."),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
        examples: &[
            "pagella forms list in.pdf --json",
            "pagella forms fill in.pdf --set name=Alice -o out.pdf",
        ],
    },
    CommandSpec {
        name: "validate",
        usage: "pagella validate <in.pdf|in.ofd> --profile <pdfa|pdfua|signature|gm|gongwen|pdfx|ofd11> [--json] [--password <pw>]",
        summary: "Validate a document against a conformance profile.",
        milestone: "M2",
        options: &[
            ("--profile <name>", "Conformance profile to check."),
            ("--json", "Emit a pagella.validate/v1 JSON report."),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
        examples: &[
            "pagella validate in.pdf --profile pdfa --json",
            "pagella validate in.pdf --profile pdfua",
        ],
    },
    CommandSpec {
        name: "merge",
        usage: "pagella merge <a.pdf> <b.pdf> ... -o <out.pdf> [--password <pw>]",
        summary: "Merge several PDFs into one.",
        milestone: "M2",
        options: &[
            ("-o, --output <file>", "Output file."),
            ("--password <pw>", "Password for encrypted inputs."),
        ],
        examples: &[
            "pagella merge a.pdf b.pdf -o merged.pdf",
            "pagella merge a.pdf b.pdf c.pdf -o merged.pdf",
        ],
    },
    CommandSpec {
        name: "split",
        usage: "pagella split <in.pdf> --pages <range> -o <out-dir> [--password <pw>]",
        summary: "Split a PDF into page ranges.",
        milestone: "M2",
        options: &[
            ("--pages <range>", "Page range, e.g. 1-3,5."),
            ("-o, --output <dir>", "Output directory."),
            ("--password <pw>", "Password for encrypted PDFs."),
        ],
        examples: &[
            "pagella split in.pdf --pages 1-3 -o parts/",
            "pagella split in.pdf --pages 1,5,10 -o parts/",
        ],
    },
    CommandSpec {
        name: "models",
        usage: "pagella models <pull|verify|inspect> <name> [--manifest <file>] [--cache-dir <dir>] [--source <path>]",
        summary: "Manage local OCR / layout model weights.",
        milestone: "M5",
        options: &[
            ("pull <name>", "Download/copy and verify a model by name."),
            (
                "verify <name>",
                "Recheck a cached model hash and print its license.",
            ),
            ("--manifest <file>", "TSV model manifest."),
            ("--cache-dir <dir>", "Local model cache directory."),
            ("--source <path>", "Override local model source path."),
        ],
        examples: &[
            "pagella models pull layout-zh",
            "pagella models verify layout-zh",
        ],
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
        examples: &[
            "pagella bench --suite smoke --json",
            "pagella bench --suite scale --json",
        ],
    },
    CommandSpec {
        name: "oracle",
        usage: "pagella oracle list | pagella oracle run --suite <name> [--json] | pagella oracle run --suite <name> --cases <dir> --adapter <script> --golden <dir> [--json] | pagella oracle verify --case <sha> [--manifest <file>]",
        summary: "Run format-equivalence oracle adapters and verify corpus manifests.",
        milestone: "M0",
        options: &[
            ("list", "List registered suites."),
            ("run --suite <name>", "Run a suite and emit reports."),
            (
                "verify --case <sha>",
                "Check a corpus case license and hash record.",
            ),
            (
                "diff --kind <docx|xlsx|pptx>",
                "Compare two structured artifacts.",
            ),
            (
                "--cases <dir>",
                "Directory of external case files/directories (with --adapter and --golden).",
            ),
            (
                "--adapter <script>",
                "External script: receives a case path and prints {\"metrics\":{...}} JSON.",
            ),
            (
                "--golden <file|dir>",
                "Golden artifact for diff, or golden directory for external suites.",
            ),
            ("--actual <file>", "Actual artifact for diff."),
            ("--json", "Emit JSON on stdout."),
            (
                "--manifest <file>",
                "Corpus manifest for verify (default corpus/oracle/manifest.json).",
            ),
        ],
        examples: &[
            "pagella oracle list",
            "pagella oracle run --suite cn --json",
            "pagella oracle run --suite toy --cases examples/toy-kernel/cases --adapter examples/toy-kernel/toykv.py --golden examples/toy-kernel/golden --json",
        ],
    },
    CommandSpec {
        name: "sbom",
        usage: "pagella sbom [--lock <Cargo.lock>] [-o <bom.json>]",
        summary: "Generate a CycloneDX SBOM from Cargo.lock.",
        milestone: "M0",
        options: &[
            ("--lock <file>", "Cargo.lock path (default Cargo.lock)."),
            (
                "-o, --output <file>",
                "Write JSON to file instead of stdout.",
            ),
        ],
        examples: &["pagella sbom -o bom.json", "pagella sbom --lock Cargo.lock"],
    },
    CommandSpec {
        name: "typeset",
        usage: "pagella typeset --template <gongwen-notice|...> <in.md> -o <out.pdf>",
        summary: "Typeset Chinese official documents (GB/T 9704-2012) to PDF.",
        milestone: "K-01",
        options: &[
            ("--template <id>", "Template id under templates/gongwen/."),
            ("-o, --output <file>", "Output PDF file."),
        ],
        examples: &[
            "pagella typeset --template gongwen-notice notice.md -o notice.pdf",
            "pagella typeset --template gongwen-reply reply.md -o reply.pdf",
        ],
    },
    CommandSpec {
        name: "reverse",
        usage: "pagella reverse inspect <file.pdf|file.ofd>",
        summary: "Inspect document encryption, permissions and structure.",
        milestone: "X-01",
        options: &[(
            "inspect <file>",
            "Emit pagella.reverse/v1 JSON for a PDF or OFD.",
        )],
        examples: &[
            "pagella reverse inspect in.pdf",
            "pagella reverse inspect in.ofd",
        ],
    },
    CommandSpec {
        name: "license",
        usage: "pagella license extract <file.ofd|file.xml> [--json]",
        summary: "Extract electronic license/certificate fields.",
        milestone: "K-04",
        options: &[
            (
                "extract <file>",
                "Extract license fields from an OFD or XML license.",
            ),
            ("--json", "Emit pagella.license/v1 JSON."),
        ],
        examples: &[
            "pagella license extract license.xml --json",
            "pagella license extract license.xml",
        ],
    },
    CommandSpec {
        name: "invoice",
        usage: "pagella invoice extract <file.ofd|file.xml> [--json]",
        summary: "Extract Chinese electronic invoice fields (VAT e-invoice).",
        milestone: "K-04",
        options: &[
            (
                "extract <file>",
                "Extract invoice fields from an OFD or XML invoice.",
            ),
            ("--json", "Emit pagella.invoice/v1 JSON."),
        ],
        examples: &[
            "pagella invoice extract invoice.xml --json",
            "pagella invoice extract invoice.png",
        ],
    },
    CommandSpec {
        name: "interop",
        usage: "pagella interop --matrix [--json]",
        summary: "Run N×N format round-trip exchange matrix (docx↔pdf↔pptx).",
        milestone: "N-02",
        options: &[
            (
                "--matrix",
                "Run the exchange matrix and emit report@1 JSON.",
            ),
            ("--json", "Emit JSON on stdout."),
        ],
        examples: &[
            "pagella interop --matrix --json",
            "pagella interop --matrix",
        ],
    },
    CommandSpec {
        name: "gm",
        usage: "pagella gm <sm3|sm2-keygen|sm2-sign|sm2-verify|tsa-parse> ...",
        summary: "Self-developed SM2/SM3 and RFC 3161 time-stamp utilities.",
        milestone: "K-03",
        options: &[
            ("sm3 <file>", "Print the SM3 hash of a file."),
            ("sm2-keygen", "Generate an SM2 key pair as JSON."),
            (
                "sm2-cert <secret-hex> <cert.der>",
                "Write a self-signed SM2 certificate (DER).",
            ),
            (
                "sm2-sign <secret-hex> <file>",
                "Sign a file with SM2 (default ID).",
            ),
            (
                "sm2-verify <public-hex> <file> <signature-hex>",
                "Verify an SM2 signature.",
            ),
            (
                "tsa-parse <file>",
                "Parse an RFC 3161 request or response as JSON.",
            ),
        ],
        examples: &["pagella gm sm3 file.bin", "pagella gm sm2-keygen"],
    },
    CommandSpec {
        name: "ofd",
        usage: "pagella ofd verify-sign <file.ofd> | pagella ofd sign <in.ofd> -o <out.ofd> --secret <hex> [--seam]",
        summary: "Sign and verify OFD packages with self-developed SM2/SM3.",
        milestone: "K-03",
        options: &[
            (
                "verify-sign <file>",
                "Emit pagella.ofd-sign/v1 JSON report.",
            ),
            (
                "sign <in.ofd> -o <out.ofd> --secret <hex> [--seam]",
                "Add an SM2 signature entry (or a cross-page seam seal with --seam) to an OFD package.",
            ),
        ],
        examples: &[
            "pagella ofd verify-sign signed.ofd",
            "pagella ofd sign in.ofd -o signed.ofd --secret <hex>",
        ],
    },
    CommandSpec {
        name: "serve",
        usage: "pagella serve [--port <port>]",
        summary: "Start the optional local HTTP/JSON service.",
        milestone: "M6+",
        options: &[
            ("--port <port>", "Local port (default 8710)."),
            (
                "--token <token>",
                "Require Authorization: Bearer <token> on requests.",
            ),
        ],
        examples: &[
            "pagella serve --port 8710",
            "pagella serve --port 8710 --token secret",
        ],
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
    if !command.examples.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "EXAMPLES:");
        for example in command.examples {
            let _ = writeln!(out, "    {example}");
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "STATUS:");
    let _ = writeln!(
        out,
        "    Implemented in {}; see docs/ for the current status.",
        command.milestone
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_table_covers_all_implemented_subcommands() {
        let names: Vec<&str> = COMMANDS.iter().map(|spec| spec.name).collect();
        for expected in [
            "render", "info", "text", "diff", "edit", "merge", "split", "sbom",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
        for spec in COMMANDS {
            assert!(!spec.usage.is_empty());
            assert!(!spec.summary.is_empty());
        }
    }

    #[test]
    fn renders_top_level_and_command_help() {
        let top = top_level_help("1.0.0");
        assert!(top.contains("pagella 1.0.0"));
        let spec = find_command("info").expect("info spec");
        let help = command_help(spec);
        assert!(help.contains("info"));
        assert!(help.contains("EXAMPLES:"));
        assert!(help.contains("pagella info input.pdf --json"));
        assert!(find_command("nope").is_none());
    }

    #[test]
    fn every_command_has_at_least_two_examples() {
        for spec in COMMANDS {
            assert!(
                spec.examples.len() >= 2,
                "command `{}` has fewer than 2 examples",
                spec.name
            );
        }
    }
}
