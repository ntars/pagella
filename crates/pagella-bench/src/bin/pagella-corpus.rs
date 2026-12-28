//! `pagella-corpus` — corpus manifest tooling.
//!
//! Subcommands:
//! - `verify`  recompute SHA-256 and size of every registered file
//! - `add`     register a single file
//! - `scan`    register every file under a directory
//! - `import`  register files from a TSV list (`path<TAB>url[<TAB>category[<TAB>lang]]`)
//! - `stats`   print manifest statistics as JSON

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pagella_bench::corpus::{
    CORPUS_SCHEMA, CorpusEntry, Manifest, collect_files, infer_format, sha256_file,
};

const DEFAULT_MANIFEST: &str = "corpus/manifest.json";

const USAGE: &str = "\
pagella-corpus — Pagella corpus manifest tooling

USAGE:
    pagella-corpus verify [--manifest PATH] [--root PATH]
    pagella-corpus add    --manifest PATH --id ID --path REL --format FMT --category CAT
                          --lang LANG --source-id SRC --source-url URL --license LIC
                          --redistributable true|false --purpose TEXT [--notes TEXT]
    pagella-corpus scan   --manifest PATH --dir DIR --root ROOT --source-id SRC
                          --source-url-base URL --license LIC --redistributable true|false
                          --purpose TEXT [--category CAT] [--lang LANG] [--format auto]
    pagella-corpus import --manifest PATH --root ROOT --list TSV --source-id SRC
                          --license LIC --redistributable true|false --purpose TEXT
                          [--category CAT] [--lang LANG] [--notes TEXT]
    pagella-corpus stats  [--manifest PATH]
    pagella-corpus governance [--manifest PATH]

Options may also be passed as `--key=value`.
";

struct Args {
    options: BTreeMap<String, String>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = BTreeMap::new();
        let mut iter = raw.peekable();
        while let Some(arg) = iter.next() {
            let Some(rest) = arg.strip_prefix("--") else {
                return Err(format!("unexpected positional argument `{arg}`"));
            };
            if let Some((key, value)) = rest.split_once('=') {
                options.insert(key.to_owned(), value.to_owned());
            } else {
                let value = iter
                    .next()
                    .ok_or_else(|| format!("option `--{rest}` requires a value"))?;
                options.insert(rest.to_owned(), value);
            }
        }
        Ok(Self { options })
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.options.get(key).map(String::as_str)
    }

    fn require(&self, key: &str) -> Result<&str, String> {
        self.get(key)
            .ok_or_else(|| format!("missing required option `--{key}`"))
    }

    fn bool(&self, key: &str) -> Result<bool, String> {
        match self.require(key)? {
            "true" | "yes" | "1" => Ok(true),
            "false" | "no" | "0" => Ok(false),
            other => Err(format!(
                "option `--{key}` expects true|false, got `{other}`"
            )),
        }
    }
}

fn manifest_path(args: &Args) -> PathBuf {
    PathBuf::from(args.get("manifest").unwrap_or(DEFAULT_MANIFEST))
}

fn load_or_empty(path: &Path) -> Result<Manifest, String> {
    if path.exists() {
        Manifest::load(path)
    } else {
        Ok(Manifest {
            schema: CORPUS_SCHEMA.to_owned(),
            generated_at: String::new(),
            entries: Vec::new(),
        })
    }
}

fn relative_path(root: &Path, file: &Path) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    file.strip_prefix(&root)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            file.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

struct VerifySummary {
    total: usize,
    missing: usize,
    mismatched: usize,
    duplicates: usize,
}

impl VerifySummary {
    fn is_ok(&self) -> bool {
        self.missing == 0 && self.mismatched == 0 && self.duplicates == 0
    }
}

fn verify_manifest(manifest_path: &Path, root: &Path) -> Result<VerifySummary, String> {
    let manifest = Manifest::load(manifest_path)?;
    let mut missing = 0usize;
    let mut mismatched = 0usize;
    let mut seen = BTreeMap::<&str, usize>::new();
    for entry in &manifest.entries {
        *seen.entry(entry.id.as_str()).or_default() += 1;
        let file = root.join(&entry.path);
        if !file.is_file() {
            missing += 1;
            eprintln!("missing: {} ({})", entry.id, file.display());
            continue;
        }
        let (sha256, bytes) =
            sha256_file(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        if sha256 != entry.sha256 || bytes != entry.bytes {
            mismatched += 1;
            eprintln!(
                "mismatch: {} (expected {} / {} bytes, got {} / {} bytes)",
                entry.id, entry.sha256, entry.bytes, sha256, bytes
            );
        }
    }
    let duplicates = seen.values().filter(|count| **count > 1).count();
    Ok(VerifySummary {
        total: manifest.entries.len(),
        missing,
        mismatched,
        duplicates,
    })
}

fn cmd_verify(args: &Args) -> Result<ExitCode, String> {
    let manifest_path = manifest_path(args);
    let root = args
        .get("root")
        .map(PathBuf::from)
        .or_else(|| manifest_path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let summary = verify_manifest(&manifest_path, &root)?;
    println!(
        "verified {}/{} entries (missing={}, mismatched={}, duplicate_ids={})",
        summary.total - summary.missing - summary.mismatched,
        summary.total,
        summary.missing,
        summary.mismatched,
        summary.duplicates
    );
    Ok(if summary.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn cmd_add(args: &Args) -> Result<ExitCode, String> {
    let manifest_path = manifest_path(args);
    let mut manifest = load_or_empty(&manifest_path)?;
    let root = args
        .get("root")
        .map(PathBuf::from)
        .or_else(|| manifest_path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let path = PathBuf::from(args.require("path")?);
    let (sha256, bytes) =
        sha256_file(&path).map_err(|error| format!("cannot hash {}: {error}", path.display()))?;
    let id = args.require("id")?.to_owned();
    if manifest.entries.iter().any(|entry| entry.id == id) {
        return Err(format!("duplicate entry id `{id}`"));
    }
    let format = args
        .get("format")
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| infer_format(&path));
    manifest.entries.push(CorpusEntry {
        id,
        path: args
            .get("rel-path")
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| relative_path(&root, &path)),
        sha256,
        bytes,
        format,
        category: args.require("category")?.to_owned(),
        lang: args.get("lang").unwrap_or("und").to_owned(),
        source_id: args.require("source-id")?.to_owned(),
        source_url: args.require("source-url")?.to_owned(),
        license: args.require("license")?.to_owned(),
        redistributable: args.bool("redistributable")?,
        purpose: args.require("purpose")?.to_owned(),
        notes: args.get("notes").unwrap_or_default().to_owned(),
    });
    manifest.save(&manifest_path)?;
    println!(
        "added {} entries -> {}",
        manifest.entries.len(),
        manifest_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn cmd_scan(args: &Args) -> Result<ExitCode, String> {
    let manifest_path = manifest_path(args);
    let mut manifest = load_or_empty(&manifest_path)?;
    let root = args
        .get("root")
        .map(PathBuf::from)
        .or_else(|| manifest_path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = PathBuf::from(args.require("dir")?);
    let files =
        collect_files(&dir).map_err(|error| format!("cannot scan {}: {error}", dir.display()))?;
    let source_id = args.require("source-id")?;
    let source_url_base = args.require("source-url-base")?;
    let license = args.require("license")?;
    let redistributable = args.bool("redistributable")?;
    let purpose = args.require("purpose")?;
    let category = args.get("category").unwrap_or("unclassified");
    let lang = args.get("lang").unwrap_or("und");
    let format_override = args.get("format").unwrap_or("auto");

    let existing: std::collections::BTreeSet<String> = manifest
        .entries
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    let mut next_index = manifest.entries.len() + 1;
    let mut added = 0usize;
    for file in files {
        let rel_path = relative_path(&root, &file);
        if existing.contains(&rel_path) {
            continue;
        }
        let (sha256, bytes) = sha256_file(&file)
            .map_err(|error| format!("cannot hash {}: {error}", file.display()))?;
        let format = if format_override == "auto" {
            infer_format(&file)
        } else {
            format_override.to_owned()
        };
        let file_name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        manifest.entries.push(CorpusEntry {
            id: format!("{source_id}-{next_index:04}"),
            path: rel_path.clone(),
            sha256,
            bytes,
            format,
            category: category.to_owned(),
            lang: lang.to_owned(),
            source_id: source_id.to_owned(),
            source_url: format!("{}/{}", source_url_base.trim_end_matches('/'), file_name),
            license: license.to_owned(),
            redistributable,
            purpose: purpose.to_owned(),
            notes: String::new(),
        });
        next_index += 1;
        added += 1;
    }
    let scanned = manifest.entries.len() - added;
    manifest.save(&manifest_path)?;
    println!(
        "scanned {scanned} files: added {added}, total {} -> {}",
        manifest.entries.len(),
        manifest_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn cmd_import(args: &Args) -> Result<ExitCode, String> {
    let manifest_path = manifest_path(args);
    let mut manifest = load_or_empty(&manifest_path)?;
    let root = args
        .get("root")
        .map(PathBuf::from)
        .or_else(|| manifest_path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let list_path = PathBuf::from(args.require("list")?);
    let text = std::fs::read_to_string(&list_path)
        .map_err(|error| format!("cannot read {}: {error}", list_path.display()))?;
    let source_id = args.require("source-id")?;
    let license = args.require("license")?;
    let redistributable = args.bool("redistributable")?;
    let purpose = args.require("purpose")?;
    let default_category = args.get("category").unwrap_or("unclassified");
    let default_lang = args.get("lang").unwrap_or("und");
    let notes = args.get("notes").unwrap_or_default();

    let existing: std::collections::BTreeSet<String> = manifest
        .entries
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    let mut next_index = manifest.entries.len() + 1;
    let mut added = 0usize;
    for (line_number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 {
            return Err(format!(
                "{}:{}: expected at least `path<TAB>url`",
                list_path.display(),
                line_number + 1
            ));
        }
        let rel_path = fields[0].trim().to_owned();
        let source_url = fields[1].trim().to_owned();
        let category = fields.get(2).map_or(default_category, |value| value.trim());
        let lang = fields.get(3).map_or(default_lang, |value| value.trim());
        if existing.contains(&rel_path) {
            continue;
        }
        let file = root.join(&rel_path);
        let (sha256, bytes) = sha256_file(&file)
            .map_err(|error| format!("cannot hash {}: {error}", file.display()))?;
        let format = infer_format(&file);
        manifest.entries.push(CorpusEntry {
            id: format!("{source_id}-{next_index:04}"),
            path: rel_path,
            sha256,
            bytes,
            format,
            category: category.to_owned(),
            lang: lang.to_owned(),
            source_id: source_id.to_owned(),
            source_url,
            license: license.to_owned(),
            redistributable,
            purpose: purpose.to_owned(),
            notes: notes.to_owned(),
        });
        next_index += 1;
        added += 1;
    }
    manifest.save(&manifest_path)?;
    println!(
        "imported {added} entries, total {} -> {}",
        manifest.entries.len(),
        manifest_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn cmd_stats(args: &Args) -> Result<ExitCode, String> {
    let manifest = Manifest::load(&manifest_path(args))?;
    let stats = manifest.stats();
    let text = serde_json::to_string_pretty(&stats).map_err(|error| error.to_string())?;
    println!("{text}");
    Ok(ExitCode::SUCCESS)
}

fn cmd_governance(args: &Args) -> Result<ExitCode, String> {
    let manifest = Manifest::load(&manifest_path(args))?;
    let report = manifest.governance();
    let text = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    println!("{text}");
    Ok(ExitCode::SUCCESS)
}

fn run() -> Result<ExitCode, String> {
    let mut raw = env::args().skip(1);
    let Some(command) = raw.next() else {
        return Err(USAGE.to_owned());
    };
    if matches!(command.as_str(), "-h" | "--help" | "help") {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let args = Args::parse(raw)?;
    match command.as_str() {
        "verify" => cmd_verify(&args),
        "add" => cmd_add(&args),
        "scan" => cmd_scan(&args),
        "import" => cmd_import(&args),
        "stats" => cmd_stats(&args),
        "governance" => cmd_governance(&args),
        other => Err(format!("unknown subcommand `{other}`\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(pairs: &[&str]) -> Args {
        Args::parse(pairs.iter().map(|s| s.to_string())).expect("args")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pagella-corpus-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn parses_args_with_pairs_equals_and_validation() {
        let parsed = args(&["--manifest", "m.json", "--flag=true", "--root=/tmp"]);
        assert_eq!(parsed.get("manifest"), Some("m.json"));
        assert_eq!(parsed.get("flag"), Some("true"));
        assert_eq!(parsed.get("root"), Some("/tmp"));
        assert!(parsed.bool("flag").expect("bool"));
        assert!(parsed.require("missing").is_err());
        assert!(parsed.bool("manifest").is_err());
        assert!(Args::parse(["positional".to_string()].into_iter()).is_err());
        assert!(Args::parse(["--only".to_string()].into_iter()).is_err());
    }

    #[test]
    fn add_verify_mismatch_and_stats_flow() {
        let dir = temp_dir("add");
        let manifest = dir.join("manifest.json");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"hello corpus").expect("sample file");
        let manifest_arg = manifest.to_string_lossy().into_owned();
        let root_arg = dir.to_string_lossy().into_owned();
        let file_arg = file.to_string_lossy().into_owned();

        let add = args(&[
            "--manifest",
            &manifest_arg,
            "--root",
            &root_arg,
            "--path",
            &file_arg,
            "--id",
            "case-1",
            "--category",
            "test",
            "--source-id",
            "src",
            "--source-url",
            "https://example.invalid/a",
            "--license",
            "MIT",
            "--redistributable",
            "true",
            "--purpose",
            "test",
        ]);
        assert!(cmd_add(&add).is_ok());

        // Duplicate id is rejected.
        let duplicate = args(&[
            "--manifest",
            &manifest_arg,
            "--root",
            &root_arg,
            "--path",
            &file_arg,
            "--id",
            "case-1",
            "--category",
            "test",
            "--source-id",
            "src",
            "--source-url",
            "https://example.invalid/a",
            "--license",
            "MIT",
            "--redistributable",
            "true",
            "--purpose",
            "test",
        ]);
        assert!(cmd_add(&duplicate).is_err());

        let summary = verify_manifest(&manifest, &dir).expect("verify");
        assert!(summary.is_ok());
        assert_eq!(summary.total, 1);

        // Mutating the file breaks verification.
        std::fs::write(&file, b"changed").expect("mutate");
        let summary = verify_manifest(&manifest, &dir).expect("verify mismatch");
        assert_eq!(summary.mismatched, 1);
        assert!(!summary.is_ok());

        let stats = args(&["--manifest", &manifest_arg]);
        assert!(cmd_stats(&stats).is_ok());
        assert!(cmd_governance(&stats).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scan_and_import_roundtrip() {
        let dir = temp_dir("scan");
        let manifest = dir.join("manifest.json");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).expect("data dir");
        std::fs::write(data.join("one.docx"), b"docx-bytes").expect("write");
        std::fs::write(data.join("two.pdf"), b"%PDF-1.4 test").expect("write");
        let manifest_arg = manifest.to_string_lossy().into_owned();
        let root_arg = dir.to_string_lossy().into_owned();
        let data_arg = data.to_string_lossy().into_owned();

        let scan = args(&[
            "--manifest",
            &manifest_arg,
            "--root",
            &root_arg,
            "--dir",
            &data_arg,
            "--source-id",
            "scan",
            "--source-url-base",
            "https://example.invalid/base/",
            "--license",
            "MIT",
            "--redistributable",
            "true",
            "--purpose",
            "test",
        ]);
        assert!(cmd_scan(&scan).is_ok());
        let summary = verify_manifest(&manifest, &dir).expect("verify");
        assert!(summary.is_ok());
        assert_eq!(summary.total, 2);

        // Import one more file from a TSV list.
        std::fs::write(dir.join("three.epub"), b"epub").expect("write");
        let list = dir.join("list.tsv");
        std::fs::write(
            &list,
            "# comment\nthree.epub\thttps://example.invalid/three\tcat\tzh\n",
        )
        .expect("tsv");
        let list_arg = list.to_string_lossy().into_owned();
        let import = args(&[
            "--manifest",
            &manifest_arg,
            "--root",
            &root_arg,
            "--list",
            &list_arg,
            "--source-id",
            "imp",
            "--license",
            "MIT",
            "--redistributable",
            "true",
            "--purpose",
            "test",
        ]);
        assert!(cmd_import(&import).is_ok());
        let summary = verify_manifest(&manifest, &dir).expect("verify after import");
        assert!(summary.is_ok());
        assert_eq!(summary.total, 3);
        let _ = std::fs::remove_dir_all(dir);
    }
}
