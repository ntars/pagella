//! Model manifest parsing, SHA-256 verification, and local cache installation.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// One publication entry in a model manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSpec {
    /// Model name used by `pagella models pull <name>`.
    pub name: String,
    /// Cached filename.
    pub filename: String,
    /// Expected lowercase or uppercase SHA-256 hex digest.
    pub sha256: String,
    /// Expected byte length (`0` skips the size check).
    pub bytes: u64,
    /// License identifier.
    pub license: String,
    /// Optional local path or URL source recorded by the manifest.
    pub source: Option<String>,
}

/// Errors produced by model cache operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    /// Manifest line is malformed.
    InvalidManifest(String),
    /// Model name was not present in the manifest.
    UnknownModel(String),
    /// Downloaded bytes do not match the expected digest.
    HashMismatch {
        /// Model name.
        name: String,
        /// Expected digest.
        expected: String,
        /// Actual digest.
        actual: String,
    },
    /// File system or I/O failure.
    Io(String),
}

impl fmt::Display for ModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidManifest(message) => {
                write!(formatter, "invalid model manifest: {message}")
            }
            Self::UnknownModel(name) => write!(formatter, "unknown model `{name}`"),
            Self::HashMismatch {
                name,
                expected,
                actual,
            } => write!(
                formatter,
                "model `{name}` hash mismatch: expected {expected}, got {actual}"
            ),
            Self::Io(message) => write!(formatter, "model cache I/O: {message}"),
        }
    }
}

impl std::error::Error for ModelError {}

/// Computes a lowercase SHA-256 hex digest.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// Parses a tab-separated model manifest.
///
/// Each non-empty, non-`#` line is `name<TAB>filename<TAB>sha256<TAB>bytes<TAB>license`.
/// Duplicate names and malformed/incorrectly sized digests are rejected.
pub fn parse_manifest(text: &str) -> Result<Vec<ModelSpec>, ModelError> {
    let mut specs = Vec::new();
    for (line_index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 5 && fields.len() != 6 {
            return Err(ModelError::InvalidManifest(format!(
                "line {} has {} fields (expected 5 or 6)",
                line_index + 1,
                fields.len()
            )));
        }
        let name = fields[0].trim();
        let filename = fields[1].trim();
        let sha256 = fields[2].trim();
        if name.is_empty()
            || filename.is_empty()
            || filename.contains('/')
            || filename.contains('\\')
        {
            return Err(ModelError::InvalidManifest(format!(
                "line {} has invalid name or filename",
                line_index + 1
            )));
        }
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ModelError::InvalidManifest(format!(
                "line {} has invalid sha256",
                line_index + 1
            )));
        }
        let bytes = fields[3].trim().parse::<u64>().map_err(|_| {
            ModelError::InvalidManifest(format!("line {} has invalid byte count", line_index + 1))
        })?;
        let license = fields[4].trim();
        if license.is_empty() {
            return Err(ModelError::InvalidManifest(format!(
                "line {} has empty license",
                line_index + 1
            )));
        }
        if specs.iter().any(|spec: &ModelSpec| spec.name == name) {
            return Err(ModelError::InvalidManifest(format!(
                "duplicate model name `{name}`"
            )));
        }
        let source = fields
            .get(5)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        specs.push(ModelSpec {
            name: name.to_owned(),
            filename: filename.to_owned(),
            sha256: sha256.to_ascii_lowercase(),
            bytes,
            license: license.to_owned(),
            source,
        });
    }
    Ok(specs)
}

/// Verifies bytes against a model spec's size and SHA-256 digest.
pub fn verify_model_bytes(spec: &ModelSpec, bytes: &[u8]) -> Result<(), ModelError> {
    if spec.bytes != 0 && bytes.len() as u64 != spec.bytes {
        return Err(ModelError::HashMismatch {
            name: spec.name.clone(),
            expected: format!("{} bytes", spec.bytes),
            actual: format!("{} bytes", bytes.len()),
        });
    }
    let actual = sha256_hex(bytes);
    if actual != spec.sha256.to_ascii_lowercase() {
        return Err(ModelError::HashMismatch {
            name: spec.name.clone(),
            expected: spec.sha256.to_ascii_lowercase(),
            actual,
        });
    }
    Ok(())
}

/// Returns the cache path for a spec under `cache_dir`.
#[must_use]
pub fn cache_path(cache_dir: &Path, spec: &ModelSpec) -> PathBuf {
    cache_dir.join(&spec.filename)
}

/// Verifies and writes model bytes into the local cache.
pub fn install_model(
    cache_dir: &Path,
    spec: &ModelSpec,
    bytes: &[u8],
) -> Result<PathBuf, ModelError> {
    verify_model_bytes(spec, bytes)?;
    fs::create_dir_all(cache_dir).map_err(|error| ModelError::Io(error.to_string()))?;
    let destination = cache_path(cache_dir, spec);
    fs::write(&destination, bytes).map_err(|error| ModelError::Io(error.to_string()))?;
    Ok(destination)
}

/// Reads a cached model file and verifies it against the spec.
pub fn verify_cached_model(cache_dir: &Path, spec: &ModelSpec) -> Result<PathBuf, ModelError> {
    let path = cache_path(cache_dir, spec);
    let bytes = fs::read(&path).map_err(|error| ModelError::Io(error.to_string()))?;
    verify_model_bytes(spec, &bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_and_rejects_bad_lines() {
        let manifest = "# name\tfile\tsha256\tbytes\tlicense\n\
demo.bin\tdemo.bin\tba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\t3\tMIT\n";
        let specs = parse_manifest(manifest).expect("parse manifest");
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].name, "demo.bin");
        assert_eq!(specs[0].license, "MIT");
        let with_source = parse_manifest(
            "demo.bin\tdemo.bin\tba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\t3\tMIT\tmodels/demo.bin\n",
        )
        .expect("source field");
        assert_eq!(with_source[0].source.as_deref(), Some("models/demo.bin"));
        assert!(parse_manifest("bad\tline\n").is_err());
        assert!(parse_manifest("a\tb\tzz\t3\tMIT\n").is_err());
        assert!(parse_manifest("a\tb/../c\tba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\t3\tMIT\n").is_err());
    }

    #[test]
    fn verifies_sha256_and_installs_cache_entry() {
        let spec = ModelSpec {
            name: "demo".to_owned(),
            filename: "demo.bin".to_owned(),
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_owned(),
            bytes: 3,
            license: "MIT".to_owned(),
            source: None,
        };
        assert!(verify_model_bytes(&spec, b"abc").is_ok());
        assert!(matches!(
            verify_model_bytes(&spec, b"abcd"),
            Err(ModelError::HashMismatch { .. })
        ));
        let dir = std::env::temp_dir().join(format!("pagella-models-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let installed = install_model(&dir, &spec, b"abc").expect("install");
        assert_eq!(installed, dir.join("demo.bin"));
        assert_eq!(verify_cached_model(&dir, &spec).expect("verify"), installed);
        assert_eq!(fs::read(&installed).expect("read"), b"abc");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// Errors produced by the minimal HTTP model source fetcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpFetchError {
    /// URL is not an absolute `http://` URL.
    InvalidUrl(String),
    /// Socket or stream failure.
    Io(String),
    /// Unexpected HTTP status.
    Status(u16),
    /// Response exceeded the configured byte limit.
    TooLarge,
    /// Too many redirects.
    RedirectLimit,
}

impl std::fmt::Display for HttpFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUrl(url) => write!(f, "invalid HTTP URL `{url}`"),
            Self::Io(error) => write!(f, "HTTP I/O error: {error}"),
            Self::Status(status) => write!(f, "HTTP status {status}"),
            Self::TooLarge => write!(f, "HTTP response exceeded the byte limit"),
            Self::RedirectLimit => write!(f, "HTTP redirect limit exceeded"),
        }
    }
}

impl std::error::Error for HttpFetchError {}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), HttpFetchError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| HttpFetchError::InvalidUrl(url.to_owned()))?;
    let (authority, path) = rest
        .split_once('/')
        .map_or((rest, "/"), |(authority, path)| (authority, path));
    if authority.is_empty() || authority.contains('@') {
        return Err(HttpFetchError::InvalidUrl(url.to_owned()));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>()
                .map_err(|_| HttpFetchError::InvalidUrl(url.to_owned()))?,
        ),
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(HttpFetchError::InvalidUrl(url.to_owned()));
    }
    Ok((host.to_owned(), port, format!("/{path}")))
}

fn read_http_response(url: &str) -> Result<HttpResponse, HttpFetchError> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;

    let (host, port, path) = parse_http_url(url)?;
    let mut stream = TcpStream::connect((host.as_str(), port))
        .map_err(|error| HttpFetchError::Io(error.to_string()))?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .map_err(|error| HttpFetchError::Io(error.to_string()))?;
    write!(
        stream,
        "GET {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: pagella-model-fetch\r\nConnection: close\r\n\r\n"
    )
    .map_err(|error| HttpFetchError::Io(error.to_string()))?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|error| HttpFetchError::Io(error.to_string()))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| HttpFetchError::Io("malformed HTTP status line".to_owned()))?;
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|error| HttpFetchError::Io(error.to_string()))?;
        if line == "\r\n" || line == "\n" || line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let content_length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok());
    let mut body = Vec::new();
    if let Some(length) = content_length {
        body.resize(length, 0);
        reader
            .read_exact(&mut body)
            .map_err(|error| HttpFetchError::Io(error.to_string()))?;
    } else {
        reader
            .read_to_end(&mut body)
            .map_err(|error| HttpFetchError::Io(error.to_string()))?;
    }
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

/// Downloads a model source over plain HTTP with redirect and size limits.
/// Inspects a cached GGUF model regardless of quantization.
///
/// Returns one line per tensor as `TENSOR <name> <dims> [quant]`; metadata
/// keys are emitted as `META key=value` lines first. F32 and Q8_0 layouts
/// are both supported; anything else is an `ModelError::Unsupported`-style
/// message via the returned error string.
#[cfg(test)]
mod inspect_tests {
    use super::*;
    use crate::gguf::{GgufQuantTensor, GgufTensor, write_gguf_f32_multi, write_gguf_q8_0_multi};

    #[test]
    fn inspects_f32_and_q8_0_models() {
        let dir = std::env::temp_dir().join(format!("pagella-inspect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let f32_bytes = write_gguf_f32_multi(&[GgufTensor {
            name: "f32.weight".to_owned(),
            dims: vec![2, 2],
            data: vec![0.1, 0.2, 0.3, 0.4],
        }])
        .expect("write f32");
        let f32_path = dir.join("f32.gguf");
        std::fs::write(&f32_path, &f32_bytes).expect("write file");
        let f32_lines = inspect_cached_gguf(&f32_path).expect("inspect f32");
        assert_eq!(f32_lines, vec!["TENSOR f32.weight 2x2 f32".to_owned()]);

        let q8_bytes = write_gguf_q8_0_multi(&[GgufQuantTensor {
            name: "q8.weight".to_owned(),
            dims: vec![2],
            scale: 0.5,
            data: vec![10, -10],
        }])
        .expect("write q8");
        let q8_path = dir.join("q8.gguf");
        std::fs::write(&q8_path, &q8_bytes).expect("write file");
        let q8_lines = inspect_cached_gguf(&q8_path).expect("inspect q8");
        assert_eq!(q8_lines, vec!["TENSOR q8.weight 2 q8_0".to_owned()]);

        let bad_path = dir.join("bad.bin");
        std::fs::write(&bad_path, b"not gguf").expect("write file");
        assert!(inspect_cached_gguf(&bad_path).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Inspects a cached GGUF model file and returns `TENSOR`/`META` lines.
///
/// F32 files include metadata lines; Q8_0 files report each tensor with a
/// `q8_0` tag. Non-GGUF files return an I/O error.
pub fn inspect_cached_gguf(path: &Path) -> Result<Vec<String>, ModelError> {
    use crate::gguf::{read_gguf_f32_multi_with_metadata, read_gguf_q8_0_multi};
    let bytes = std::fs::read(path)
        .map_err(|error| ModelError::Io(format!("failed to read `{}`: {error}", path.display())))?;
    let mut lines = Vec::new();
    if bytes.get(0..4) == Some(b"GGUF") {
        // Distinguish F32 from Q8_0 by the tensor type recorded per entry.
        if let Ok((file, metadata)) = read_gguf_f32_multi_with_metadata(&bytes) {
            for (key, value) in metadata {
                lines.push(format!("META {key}={value}"));
            }
            for tensor in file.tensors {
                lines.push(format!(
                    "TENSOR {} {} f32",
                    tensor.name,
                    tensor
                        .dims
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("x")
                ));
            }
            return Ok(lines);
        }
        let file = read_gguf_q8_0_multi(&bytes)
            .map_err(|error| ModelError::Io(format!("cannot decode GGUF: {error}")))?;
        for tensor in file.tensors {
            lines.push(format!(
                "TENSOR {} {} q8_0",
                tensor.name,
                tensor
                    .dims
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("x")
            ));
        }
        return Ok(lines);
    }
    Err(ModelError::Io(format!(
        "`{}` is not a GGUF model",
        path.display()
    )))
}

/// Fetches an HTTP model source, following up to five redirects and
/// rejecting bodies larger than `max_bytes`.
pub fn fetch_http_source(url: &str, max_bytes: usize) -> Result<Vec<u8>, HttpFetchError> {
    let mut current = url.to_owned();
    for _ in 0..=5 {
        let response = read_http_response(&current)?;
        if (300..400).contains(&response.status) {
            let location = response
                .headers
                .iter()
                .find(|(name, _)| name == "location")
                .map(|(_, value)| value.as_str())
                .ok_or(HttpFetchError::Status(response.status))?;
            current = if location.starts_with("http://") {
                location.to_owned()
            } else if location.starts_with('/') {
                let (host, port, _) = parse_http_url(&current)?;
                format!("http://{host}:{port}{location}")
            } else {
                return Err(HttpFetchError::InvalidUrl(location.to_owned()));
            };
            continue;
        }
        if response.status != 200 {
            return Err(HttpFetchError::Status(response.status));
        }
        if response.body.len() > max_bytes {
            return Err(HttpFetchError::TooLarge);
        }
        let chunked = response
            .headers
            .iter()
            .any(|(name, value)| name == "transfer-encoding" && value.contains("chunked"));
        if !chunked {
            return Ok(response.body);
        }
        return decode_chunked(&response.body).ok_or(HttpFetchError::Io(
            "malformed chunked HTTP response".to_owned(),
        ));
    }
    Err(HttpFetchError::RedirectLimit)
}

fn decode_chunked(data: &[u8]) -> Option<Vec<u8>> {
    let mut position = 0usize;
    let mut output = Vec::new();
    while position < data.len() {
        let line_end = data[position..]
            .windows(2)
            .position(|window| window == b"\r\n")?
            + position;
        let size_text = std::str::from_utf8(&data[position..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?, 16).ok()?;
        position = line_end + 2;
        if size == 0 {
            return Some(output);
        }
        if position + size > data.len() {
            return None;
        }
        output.extend_from_slice(&data[position..position + size]);
        position += size + 2;
    }
    None
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(response: &'static [u8]) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 512];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(response);
            let _ = stream.shutdown(std::net::Shutdown::Write);
        });
        (format!("http://{address}/model.bin"), handle)
    }

    #[test]
    fn fetches_plain_http_source_with_size_limit() {
        let (url, handle) = serve_once(b"HTTP/1.0 200 OK\r\nContent-Length: 3\r\n\r\nabc");
        let bytes = fetch_http_source(&url, 16).expect("fetch");
        assert_eq!(bytes, b"abc");
        handle.join().expect("server thread");
        for attempt in 0..3 {
            let (url, handle) = serve_once(b"HTTP/1.0 200 OK\r\nContent-Length: 3\r\n\r\nabc");
            let result = fetch_http_source(&url, 2);
            handle.join().expect("server thread");
            match result {
                Err(HttpFetchError::TooLarge) => break,
                Err(HttpFetchError::Io(_)) if attempt < 2 => continue,
                other => panic!("expected TooLarge, got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_non_http_and_invalid_redirects() {
        assert!(matches!(
            parse_http_url("https://example.com/model"),
            Err(HttpFetchError::InvalidUrl(_))
        ));
        assert!(matches!(
            parse_http_url("http://user@example.com/model"),
            Err(HttpFetchError::InvalidUrl(_))
        ));
    }
}
