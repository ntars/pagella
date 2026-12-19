//! Minimal CycloneDX SBOM generation from a Cargo.lock file.
//!
//! Uses a line-oriented parser for the stable `[[package]]` table layout so
//! SBOM generation does not add a TOML dependency to the CLI binary.

use serde_json::{Value, json};

/// One locked package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedPackage {
    /// Package name.
    pub name: String,
    /// Package version.
    pub version: String,
    /// Source URL, if the package came from a registry or repository.
    pub source: Option<String>,
    /// Registry checksum (`sha256:` prefix stripped).
    pub checksum: Option<String>,
    /// Direct dependency names.
    pub dependencies: Vec<String>,
}

fn unquote(value: &str) -> String {
    value.trim().trim_matches('"').to_owned()
}

/// Parses the `[[package]]` entries of a Cargo.lock file.
#[must_use]
pub fn parse_lockfile(text: &str) -> Vec<LockedPackage> {
    let mut packages = Vec::new();
    let mut current: Option<LockedPackage> = None;
    let mut in_dependencies = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line == "[[package]]" {
            if let Some(package) = current.take() {
                packages.push(package);
            }
            current = Some(LockedPackage {
                name: String::new(),
                version: String::new(),
                source: None,
                checksum: None,
                dependencies: Vec::new(),
            });
            in_dependencies = false;
            continue;
        }
        let Some(package) = current.as_mut() else {
            continue;
        };
        if line.starts_with("[[") {
            in_dependencies = false;
            continue;
        }
        if line == "dependencies = [" {
            in_dependencies = true;
            continue;
        }
        if in_dependencies {
            if line == "]" {
                in_dependencies = false;
            } else if let Some(value) = line.strip_suffix(',') {
                package.dependencies.push(unquote(value));
            }
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "name" => package.name = unquote(value),
                "version" => package.version = unquote(value),
                "source" => package.source = Some(unquote(value)),
                "checksum" => {
                    let value = unquote(value);
                    package.checksum =
                        Some(value.strip_prefix("sha256:").unwrap_or(&value).to_owned());
                }
                _ => {}
            }
        }
    }
    if let Some(package) = current {
        packages.push(package);
    }
    packages
}

/// Renders a CycloneDX 1.5 JSON document from locked packages.
#[must_use]
pub fn cyclone_dx_json(packages: &[LockedPackage]) -> Value {
    let components: Vec<Value> = packages
        .iter()
        .map(|package| {
            let mut component = json!({
                "type": "library",
                "bom-ref": format!("pkg:cargo/{}@{}", package.name, package.version),
                "name": package.name,
                "version": package.version,
                "purl": format!("pkg:cargo/{}@{}", package.name, package.version),
            });
            if let Some(source) = &package.source {
                component["externalReferences"] = json!([
                    {"type": "vcs", "url": source}
                ]);
            }
            if let Some(checksum) = &package.checksum {
                component["hashes"] = json!([{
                    "alg": "SHA-256",
                    "content": checksum,
                }]);
            }
            component
        })
        .collect();
    json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": format!("urn:uuid:00000000-0000-4000-8000-{}", format!("{:012x}", packages.len())),
        "version": 1,
        "metadata": {
            "component": {
                "type": "application",
                "name": "pagella",
                "version": crate::VERSION,
            }
        },
        "components": components,
        "dependencies": packages.iter().map(|package| json!({
            "ref": format!("pkg:cargo/{}@{}", package.name, package.version),
            "dependsOn": package.dependencies.iter().map(|name| {
                packages.iter().find(|p| &p.name == name)
                    .map(|p| format!("pkg:cargo/{}@{}", p.name, p.version))
                    .unwrap_or_else(|| format!("pkg:cargo/{name}"))
            }).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"
# comment
version = 4

[[package]]
name = "alpha"
version = "1.2.3"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "abc123"
dependencies = [
 "beta",
]

[[package]]
name = "beta"
version = "0.1.0"
"#;

    #[test]
    fn parses_lockfile_packages() {
        let packages = parse_lockfile(LOCK);
        assert_eq!(packages.len(), 2);
        assert_eq!(packages[0].name, "alpha");
        assert_eq!(packages[0].version, "1.2.3");
        assert_eq!(packages[0].checksum.as_deref(), Some("abc123"));
        assert_eq!(packages[0].dependencies, vec!["beta"]);
        assert_eq!(packages[1].source, None);
    }

    #[test]
    fn generates_cyclonedx_document() {
        let packages = parse_lockfile(LOCK);
        let bom = cyclone_dx_json(&packages);
        assert_eq!(bom["bomFormat"], "CycloneDX");
        assert_eq!(bom["specVersion"], "1.5");
        assert_eq!(bom["components"].as_array().map(Vec::len), Some(2));
        assert_eq!(bom["components"][0]["hashes"][0]["content"], "abc123");
        assert_eq!(
            bom["dependencies"][0]["dependsOn"][0],
            "pkg:cargo/beta@0.1.0"
        );
    }

    #[test]
    fn parses_workspace_lockfile() {
        let packages = parse_lockfile(include_str!("../../../Cargo.lock"));
        assert!(packages.len() > 50);
        assert!(
            packages
                .iter()
                .all(|p| !p.name.is_empty() && !p.version.is_empty())
        );
    }
}
