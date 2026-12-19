//! Corpus manifest management: schema, hashing, verification, and stats.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::time::utc_now_rfc3339;

/// Schema identifier for the corpus manifest.
pub const CORPUS_SCHEMA: &str = "pagella.corpus/v1";

/// A single corpus entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusEntry {
    /// Stable unique identifier.
    pub id: String,
    /// Path relative to the corpus root (or cache root).
    pub path: String,
    /// Lowercase hex SHA-256 of the file bytes.
    pub sha256: String,
    /// File size in bytes.
    pub bytes: u64,
    /// Format: `pdf`, `docx`, `epub`, `ofd`, ...
    pub format: String,
    /// Category: `native-pdf`, `scanned-pdf`, `form-pdf`, ...
    pub category: String,
    /// Primary language tag (`zh`, `en`, `und`, ...).
    pub lang: String,
    /// Source registry id.
    pub source_id: String,
    /// Direct URL of the file.
    pub source_url: String,
    /// License identifier (SPDX where possible).
    pub license: String,
    /// Whether the file may be redistributed alongside the repository.
    pub redistributable: bool,
    /// What the file is used for.
    pub purpose: String,
    /// Free-form notes.
    pub notes: String,
}

fn required_str(value: &Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("manifest entry missing string field `{key}`"))
}

impl CorpusEntry {
    /// Serializes the entry to JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "path": self.path,
            "sha256": self.sha256,
            "bytes": self.bytes,
            "format": self.format,
            "category": self.category,
            "lang": self.lang,
            "source_id": self.source_id,
            "source_url": self.source_url,
            "license": self.license,
            "redistributable": self.redistributable,
            "purpose": self.purpose,
            "notes": self.notes,
        })
    }

    /// Parses an entry from JSON.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let bytes = value
            .get("bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| "manifest entry missing integer field `bytes`".to_owned())?;
        let redistributable = value
            .get("redistributable")
            .and_then(Value::as_bool)
            .ok_or_else(|| "manifest entry missing boolean field `redistributable`".to_owned())?;
        let notes = value
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        Ok(Self {
            id: required_str(value, "id")?,
            path: required_str(value, "path")?,
            sha256: required_str(value, "sha256")?,
            bytes,
            format: required_str(value, "format")?,
            category: required_str(value, "category")?,
            lang: required_str(value, "lang")?,
            source_id: required_str(value, "source_id")?,
            source_url: required_str(value, "source_url")?,
            license: required_str(value, "license")?,
            redistributable,
            purpose: required_str(value, "purpose")?,
            notes,
        })
    }
}

/// The corpus manifest.
#[derive(Debug, Clone)]
pub struct Manifest {
    /// Schema identifier, always [`CORPUS_SCHEMA`].
    pub schema: String,
    /// UTC timestamp of the last save.
    pub generated_at: String,
    /// Registered entries.
    pub entries: Vec<CorpusEntry>,
}

impl Manifest {
    /// Loads a manifest from disk.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| format!("invalid JSON in {}: {error}", path.display()))?;
        let schema = required_str(&value, "schema")?;
        if schema != CORPUS_SCHEMA {
            return Err(format!(
                "unsupported corpus schema `{schema}` (expected `{CORPUS_SCHEMA}`)"
            ));
        }
        let generated_at = value
            .get("generated_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let raw_entries = value
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| "manifest missing `entries` array".to_owned())?;
        let mut entries = Vec::with_capacity(raw_entries.len());
        for raw in raw_entries {
            entries.push(CorpusEntry::from_json(raw)?);
        }
        Ok(Self {
            schema,
            generated_at,
            entries,
        })
    }

    /// Saves the manifest to disk, stamping `generated_at`.
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        self.generated_at = utc_now_rfc3339();
        let value = json!({
            "schema": self.schema,
            "generated_at": self.generated_at,
            "entries": self.entries.iter().map(CorpusEntry::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&value)
            .map_err(|error| format!("cannot serialize manifest: {error}"))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        fs::write(path, format!("{text}\n"))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    /// Computes summary statistics as JSON.
    #[must_use]
    pub fn stats(&self) -> Value {
        let mut by_format: BTreeMap<&str, usize> = BTreeMap::new();
        let mut by_category: BTreeMap<&str, usize> = BTreeMap::new();
        let mut by_license: BTreeMap<&str, usize> = BTreeMap::new();
        let mut redistributable = 0usize;
        for entry in &self.entries {
            *by_format.entry(entry.format.as_str()).or_default() += 1;
            *by_category.entry(entry.category.as_str()).or_default() += 1;
            *by_license.entry(entry.license.as_str()).or_default() += 1;
            if entry.redistributable {
                redistributable += 1;
            }
        }
        json!({
            "total": self.entries.len(),
            "redistributable": redistributable,
            "not_redistributable": self.entries.len() - redistributable,
            "by_format": by_format,
            "by_category": by_category,
            "by_license": by_license,
        })
    }
    /// Audits provenance fields required for corpus governance.
    #[must_use]
    pub fn governance(&self) -> Value {
        let mut missing: BTreeMap<&str, usize> = BTreeMap::new();
        let mut incomplete = Vec::new();
        for entry in &self.entries {
            let mut entry_missing = Vec::new();
            if entry.source_id.trim().is_empty() {
                *missing.entry("source_id").or_default() += 1;
                entry_missing.push("source_id");
            }
            if entry.source_url.trim().is_empty() {
                *missing.entry("source_url").or_default() += 1;
                entry_missing.push("source_url");
            }
            if entry.license.trim().is_empty() {
                *missing.entry("license").or_default() += 1;
                entry_missing.push("license");
            }
            if entry.purpose.trim().is_empty() {
                *missing.entry("purpose").or_default() += 1;
                entry_missing.push("purpose");
            }
            if entry.sha256.trim().is_empty() {
                *missing.entry("sha256").or_default() += 1;
                entry_missing.push("sha256");
            }
            if !entry_missing.is_empty() {
                incomplete.push(json!({"id": entry.id, "fields": entry_missing}));
            }
        }
        let stats = self.stats();
        json!({
            "schema": "pagella.corpus-governance/v1",
            "total": self.entries.len(),
            "missing": missing,
            "incomplete": incomplete,
            "redistributable": stats["redistributable"],
            "not_redistributable": stats["not_redistributable"],
            "by_license": stats["by_license"],
            "compliant": incomplete.is_empty(),
        })
    }
}

/// Computes the lowercase hex SHA-256 of a byte slice.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Computes the SHA-256 and byte length of a file.
pub fn sha256_file(path: &Path) -> io::Result<(String, u64)> {
    let bytes = fs::read(path)?;
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    Ok((sha256_bytes(&bytes), len))
}

/// Infers a format label from a file extension.
#[must_use]
pub fn infer_format(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "pdf".to_owned(),
        "docx" => "docx".to_owned(),
        "epub" => "epub".to_owned(),
        "ofd" => "ofd".to_owned(),
        "" => "unknown".to_owned(),
        other => other.to_owned(),
    }
}

/// Recursively collects regular files under `root`, sorted by path.
pub fn collect_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn entry_roundtrip() {
        let entry = CorpusEntry {
            id: "x-1".to_owned(),
            path: "files/x.pdf".to_owned(),
            sha256: sha256_bytes(b"x"),
            bytes: 1,
            format: "pdf".to_owned(),
            category: "native-pdf".to_owned(),
            lang: "en".to_owned(),
            source_id: "src".to_owned(),
            source_url: "https://example.com/x.pdf".to_owned(),
            license: "MIT".to_owned(),
            redistributable: true,
            purpose: "parser".to_owned(),
            notes: String::new(),
        };
        let parsed = CorpusEntry::from_json(&entry.to_json()).expect("roundtrip");
        assert_eq!(parsed, entry);
    }

    #[test]
    fn governance_reports_missing_provenance() {
        let manifest = Manifest {
            schema: CORPUS_SCHEMA.to_owned(),
            generated_at: "2026-12-19".to_owned(),
            entries: vec![CorpusEntry {
                id: "src-0001".to_owned(),
                path: "files/a.pdf".to_owned(),
                sha256: String::new(),
                bytes: 10,
                format: "pdf".to_owned(),
                category: "pdf-regression".to_owned(),
                lang: "und".to_owned(),
                source_id: String::new(),
                source_url: String::new(),
                license: "MIT".to_owned(),
                redistributable: true,
                purpose: String::new(),
                notes: String::new(),
            }],
        };
        let report = manifest.governance();
        assert_eq!(report["schema"], "pagella.corpus-governance/v1");
        assert_eq!(report["missing"]["source_id"], 1);
        assert_eq!(report["missing"]["sha256"], 1);
        assert_eq!(report["missing"]["purpose"], 1);
        assert_eq!(report["compliant"], false);
    }

    #[test]
    fn infers_formats() {
        assert_eq!(infer_format(Path::new("a.PDF")), "pdf");
        assert_eq!(infer_format(Path::new("a.docx")), "docx");
        assert_eq!(infer_format(Path::new("a")), "unknown");
    }
}
