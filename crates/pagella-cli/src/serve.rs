//! Minimal local HTTP/JSON service and MCP-style tool adapter.
//!
//! The service binds only to loopback and exposes read-only document tools.
//! Request handling is separated from the socket loop so it can be tested
//! without binding a port.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

use serde_json::{Value, json};

use crate::help::COMMANDS;

/// Parsed HTTP request passed to the pure handler.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequest {
    /// HTTP method (`GET` or `POST`).
    pub method: String,
    /// Request target path.
    pub path: String,
    /// Decoded request body.
    pub body: Vec<u8>,
    /// Raw `Authorization` header value, when present.
    pub authorization: Option<String>,
}

/// HTTP response returned by the pure handler.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    /// Status code.
    pub status: u16,
    /// JSON response body.
    pub body: Value,
}

fn ok(body: Value) -> HttpResponse {
    HttpResponse { status: 200, body }
}

fn error(status: u16, message: impl Into<String>) -> HttpResponse {
    HttpResponse {
        status,
        body: json!({"error": message.into()}),
    }
}

fn tool_descriptors() -> Vec<Value> {
    vec![
        json!({"name": "version", "description": "Return the pagella version."}),
        json!({"name": "commands", "description": "List CLI commands."}),
        json!({
            "name": "validate_pdf",
            "description": "Validate a local PDF against a conformance profile.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "profile": {"type": "string", "enum": ["basic", "pdfa", "pdfua", "signature"]}
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "math_parse",
            "description": "Parse a LaTeX formula into a structure tree.",
            "inputSchema": {
                "type": "object",
                "properties": {"latex": {"type": "string"}},
                "required": ["latex"]
            }
        }),
        json!({
            "name": "pdf_text",
            "description": "Extract positioned text spans from a local PDF.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "page": {"type": "integer", "minimum": 1}
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "info",
            "description": "Return PDF page count, dimensions and encryption metadata.",
            "inputSchema": {
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"]
            }
        }),
        json!({
            "name": "render_page",
            "description": "Render one PDF page to PNG and return base64 data.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "page": {"type": "integer", "minimum": 1},
                    "dpi": {"type": "number", "minimum": 1, "maximum": 2400}
                },
                "required": ["path"]
            }
        }),
    ]
}

fn tool_call(name: &str, arguments: &Value) -> HttpResponse {
    match name {
        "version" => ok(json!({"version": crate::VERSION})),
        "commands" => ok(json!({
            "commands": COMMANDS.iter().map(|spec| json!({
                "name": spec.name,
                "usage": spec.usage,
                "summary": spec.summary,
                "milestone": spec.milestone,
            })).collect::<Vec<_>>()
        })),
        "validate_pdf" => {
            let path = arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| error(400, "`path` is required"))
                .and_then(|path| {
                    std::fs::read(path)
                        .map(|bytes| (path.to_owned(), bytes))
                        .map_err(|e| error(400, format!("{path}: {e}")))
                });
            let path = match path {
                Ok(path) => path,
                Err(response) => return response,
            };
            let profile = arguments
                .get("profile")
                .and_then(Value::as_str)
                .unwrap_or("basic");
            let document = match pagella_pdf::Document::open(path.1) {
                Ok(document) => document,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            let report = match pagella_write::validate_document(&document, profile) {
                Ok(report) => report,
                Err(e) => return error(400, e.to_string()),
            };
            ok(json!({
                "path": path.0,
                "profile": report.profile,
                "valid": report.is_valid(),
                "issues": report.issues.iter().map(|issue| json!({
                    "code": issue.code,
                    "message": issue.message,
                    "severity": format!("{:?}", issue.severity),
                })).collect::<Vec<_>>(),
            }))
        }
        "math_parse" => {
            let latex = arguments
                .get("latex")
                .and_then(Value::as_str)
                .ok_or_else(|| error(400, "`latex` is required"));
            let latex = match latex {
                Ok(latex) => latex,
                Err(response) => return response,
            };
            match pagella_typeset::math::parse_latex(latex) {
                Ok(tree) => ok(json!({"tree": format!("{tree:?}")})),
                Err(e) => error(400, e.to_string()),
            }
        }
        "pdf_text" => {
            let path = arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| error(400, "`path` is required"))
                .and_then(|path| {
                    std::fs::read(path)
                        .map(|bytes| (path.to_owned(), bytes))
                        .map_err(|e| error(400, format!("{path}: {e}")))
                });
            let path = match path {
                Ok(path) => path,
                Err(response) => return response,
            };
            let page_filter = match arguments.get("page") {
                None => None,
                Some(value) => match value.as_u64() {
                    Some(page) if page > 0 => Some(page as usize),
                    _ => return error(400, "`page` must be a positive integer"),
                },
            };
            let document = match pagella_pdf::Document::open(path.1) {
                Ok(document) => document,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            let pages = match pagella_pdf::text_extract::extract_text(&document) {
                Ok(pages) => pages,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            if let Some(page) = page_filter
                && page > pages.len()
            {
                return error(
                    400,
                    format!("page {page} is out of range (1..={})", pages.len()),
                );
            }
            let selected: Vec<_> = pages
                .iter()
                .filter(|p| page_filter.is_none_or(|page| p.page_index + 1 == page))
                .map(|page| {
                    json!({
                        "page": page.page_index + 1,
                        "width": page.width,
                        "height": page.height,
                        "spans": page.spans.iter().map(|span| json!({
                            "text": span.text,
                            "font_name": span.font_name,
                            "font_size": span.font_size,
                            "baseline": span.baseline,
                            "bbox": span.bbox,
                            "render_mode": span.render_mode,
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            ok(json!({"schema": "pagella.text/v1", "pages": selected}))
        }
        "info" => {
            let path = match arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| error(400, "`path` is required"))
                .and_then(|path| {
                    std::fs::read(path)
                        .map(|bytes| (path.to_owned(), bytes))
                        .map_err(|e| error(400, format!("{path}: {e}")))
                }) {
                Ok(path) => path,
                Err(response) => return response,
            };
            let document = match pagella_pdf::Document::open(path.1) {
                Ok(document) => document,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            let pages = match document.pages() {
                Ok(pages) => pages,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            ok(json!({
                "path": path.0,
                "pages": pages.len(),
                "encrypted": document.is_encrypted(),
                "version": document.version,
            }))
        }
        "render_page" => {
            let path = match arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| error(400, "`path` is required"))
                .and_then(|path| {
                    std::fs::read(path)
                        .map(|bytes| (path.to_owned(), bytes))
                        .map_err(|e| error(400, format!("{path}: {e}")))
                }) {
                Ok(path) => path,
                Err(response) => return response,
            };
            let page_number = match arguments.get("page") {
                None => 1usize,
                Some(value) => match value.as_u64() {
                    Some(page) if page > 0 => page as usize,
                    _ => return error(400, "`page` must be a positive integer"),
                },
            };
            let dpi = arguments.get("dpi").and_then(Value::as_f64).unwrap_or(72.0);
            let document = match pagella_pdf::Document::open(path.1) {
                Ok(document) => document,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            let pages = match document.pages() {
                Ok(pages) => pages,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            let Some(page) = pages.get(page_number - 1) else {
                return error(400, format!("page {page_number} is out of range"));
            };
            let rendered = match pagella_render::render_page(&document, page, dpi) {
                Ok(rendered) => rendered,
                Err(e) => return error(400, format!("{}: {e}", path.0)),
            };
            let png =
                pagella_render::png::encode_rgb(rendered.width, rendered.height, &rendered.rgb);
            ok(json!({
                "path": path.0,
                "page": page_number,
                "dpi": dpi,
                "width": rendered.width,
                "height": rendered.height,
                "png_base64": base64_encode(&png),
            }))
        }
        other => error(404, format!("unknown tool `{other}`")),
    }
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 0x03) << 4) | (b[1] >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b[1] & 0x0F) << 2) | (b[2] >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b[2] & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn mcp_request(value: &Value) -> HttpResponse {
    let method = value.get("method").and_then(Value::as_str).unwrap_or("");
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "pagella", "version": crate::VERSION},
        }),
        "notifications/initialized" => Value::Null,
        "tools/list" => json!({"tools": tool_descriptors()}),
        "tools/call" => {
            let name = value
                .get("params")
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let arguments = value
                .get("params")
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let response = tool_call(name, &arguments);
            if response.status != 200 {
                return response;
            }
            json!({"content": [{"type": "text", "text": response.body.to_string()}]})
        }
        _ => return error(404, format!("unknown MCP method `{method}`")),
    };
    ok(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Handles one HTTP request without performing any I/O.
///
/// Kept as the public unauthenticated entry point; tests and embedders use
/// it directly, while the socket loop calls [`handle_request_with_token`].
#[allow(dead_code)]
#[must_use]
pub fn handle_request(request: &HttpRequest) -> HttpResponse {
    handle_request_with_token(request, None)
}

/// Handles one HTTP request, optionally requiring a bearer token.
///
/// When `token` is `Some`, every endpoint except `GET /health` requires an
/// `Authorization: Bearer <token>` header; missing or incorrect tokens get a
/// 401 response.
#[must_use]
pub fn handle_request_with_token(request: &HttpRequest, token: Option<&str>) -> HttpResponse {
    if let Some(token) = token
        && !(request.method == "GET" && request.path == "/health")
    {
        let supplied = request.authorization.as_deref().and_then(|value| {
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("bearer "))
        });
        if supplied != Some(token) {
            return HttpResponse {
                status: 401,
                body: json!({"error": "unauthorized"}),
            };
        }
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/health") => ok(json!({"status": "ok", "version": crate::VERSION})),
        ("GET", "/commands") => {
            let _ = &request.body;
            tool_call("commands", &json!({}))
        }
        ("POST", "/tool") | ("POST", "/tools/call") => {
            let value: Value = match serde_json::from_slice(&request.body) {
                Ok(value) => value,
                Err(e) => return error(400, format!("invalid JSON: {e}")),
            };
            let name = value.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = value.get("arguments").cloned().unwrap_or_else(|| json!({}));
            tool_call(name, &arguments)
        }
        ("POST", "/mcp") => {
            let value: Value = match serde_json::from_slice(&request.body) {
                Ok(value) => value,
                Err(e) => return error(400, format!("invalid JSON: {e}")),
            };
            mcp_request(&value)
        }
        (_, path) => error(404, format!("unknown endpoint `{path}`")),
    }
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<HttpRequest> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
    let mut content_length = 0usize;
    let mut authorization = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case("authorization") {
                authorization = Some(value.trim().to_owned());
            }
        }
    }
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body)?;
    Ok(HttpRequest {
        method,
        path,
        body,
        authorization,
    })
}

/// Runs the loopback HTTP server until interrupted.
#[allow(dead_code)]
pub fn serve(port: u16) -> std::io::Result<()> {
    serve_with_token(port, None)
}

/// Runs the loopback HTTP server with an optional bearer-token check.
pub fn serve_with_token(port: u16, token: Option<String>) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let request = match read_request(&mut stream) {
            Ok(request) => request,
            Err(_) => continue,
        };
        let response = handle_request_with_token(&request, token.as_deref());
        let body = serde_json::to_vec(&response.body).unwrap_or_default();
        let reason = match response.status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            _ => "Not Found",
        };
        let header = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            response.status,
            reason,
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(&body);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, path: &str, body: &str) -> HttpRequest {
        HttpRequest {
            method: method.to_owned(),
            path: path.to_owned(),
            body: body.as_bytes().to_vec(),
            authorization: None,
        }
    }

    #[test]
    fn health_and_commands_endpoints_work() {
        let health = handle_request(&request("GET", "/health", ""));
        assert_eq!(health.status, 200);
        assert_eq!(health.body["status"], "ok");
        let commands = handle_request(&request("GET", "/commands", ""));
        assert_eq!(commands.status, 200);
        assert!(
            commands.body["commands"]
                .as_array()
                .is_some_and(|a| a.len() > 10)
        );
        assert_eq!(handle_request(&request("GET", "/nope", "")).status, 404);
    }

    #[test]
    fn pdf_text_tool_extracts_spans_and_validates_page() {
        let dir = std::env::temp_dir().join(format!("pagella-serve-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("in.pdf");
        let content = b"BT /F1 12 Tf 10 20 Td (Hello) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "5 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                content.len(),
                String::from_utf8_lossy(content)
            )
            .as_bytes(),
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        std::fs::write(&path, pdf).expect("write pdf");
        let path_str = path.to_str().expect("path");
        let path_json = serde_json::to_string(path_str).expect("path json");
        let response = handle_request(&request(
            "POST",
            "/tool",
            &format!(r#"{{"name":"pdf_text","arguments":{{"path":{path_json},"page":1}}}}"#),
        ));
        assert_eq!(response.status, 200);
        assert_eq!(response.body["schema"], "pagella.text/v1");
        assert_eq!(response.body["pages"][0]["spans"][0]["text"], "Hello");
        let bad = handle_request(&request(
            "POST",
            "/tool",
            &format!(r#"{{"name":"pdf_text","arguments":{{"path":{path_json},"page":0}}}}"#),
        ));
        assert_eq!(bad.status, 400);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mcp_initialize_list_and_call_version() {
        let init = handle_request(&request(
            "POST",
            "/mcp",
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
        ));
        assert_eq!(init.status, 200);
        assert_eq!(init.body["result"]["serverInfo"]["name"], "pagella");
        let list = handle_request(&request(
            "POST",
            "/mcp",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ));
        assert!(
            list.body["result"]["tools"]
                .as_array()
                .is_some_and(|a| a.len() >= 5)
        );
        let call = handle_request(&request(
            "POST",
            "/mcp",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"version","arguments":{}}}"#,
        ));
        assert_eq!(call.status, 200);
        assert!(
            call.body["result"]["content"][0]["text"]
                .as_str()
                .is_some_and(|text| text.contains("version"))
        );
        let bad = handle_request(&request(
            "POST",
            "/mcp",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope"}}"#,
        ));
        assert_eq!(bad.status, 404);
    }
    #[test]
    fn info_and_render_page_tools_work() {
        let dir = std::env::temp_dir().join(format!("pagella-serve-info-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("in.pdf");
        let content = b"BT /F1 12 Tf 10 20 Td (Hello) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "5 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                content.len(),
                String::from_utf8_lossy(content)
            )
            .as_bytes(),
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        std::fs::write(&path, pdf).expect("write pdf");
        let path_str = path.to_str().expect("path");
        let path_json = serde_json::to_string(path_str).expect("path json");

        let info = handle_request(&request(
            "POST",
            "/tool",
            &format!(r#"{{"name":"info","arguments":{{"path":{path_json}}}}}"#),
        ));
        assert_eq!(info.status, 200);
        assert_eq!(info.body["pages"], 1);
        assert_eq!(info.body["encrypted"], false);

        let render = handle_request(&request(
            "POST",
            "/tool",
            &format!(
                r#"{{"name":"render_page","arguments":{{"path":{path_json},"page":1,"dpi":72}}}}"#
            ),
        ));
        assert_eq!(render.status, 200);
        assert_eq!(render.body["page"], 1);
        assert!(
            render.body["png_base64"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );

        let bad_page = handle_request(&request(
            "POST",
            "/tool",
            &format!(r#"{{"name":"render_page","arguments":{{"path":{path_json},"page":9}}}}"#),
        ));
        assert_eq!(bad_page.status, 400);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod auth_tests {
    use super::*;

    fn request_with_auth(method: &str, path: &str, body: &str, auth: Option<&str>) -> HttpRequest {
        HttpRequest {
            method: method.to_owned(),
            path: path.to_owned(),
            body: body.as_bytes().to_vec(),
            authorization: auth.map(str::to_owned),
        }
    }

    #[test]
    fn base64_encode_known_vectors() {
        // RFC 4648 test vectors.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn tool_call_error_paths() {
        // pdf_text without a path.
        let resp = tool_call("pdf_text", &json!({}));
        assert_eq!(resp.status, 400);
        // pdf_text with a nonexistent file.
        let resp = tool_call("pdf_text", &json!({"path": "/no/such/file.pdf"}));
        assert_eq!(resp.status, 400);
        // info without a path.
        let resp = tool_call("info", &json!({}));
        assert_eq!(resp.status, 400);
        // render_page without a path.
        let resp = tool_call("render_page", &json!({}));
        assert_eq!(resp.status, 400);
        // validate_pdf without a path.
        let resp = tool_call("validate_pdf", &json!({}));
        assert_eq!(resp.status, 400);
        // math_parse without a latex.
        let resp = tool_call("math_parse", &json!({}));
        assert_eq!(resp.status, 400);
        // Unknown tool.
        let resp = tool_call("bogus_tool", &json!({}));
        assert_eq!(resp.status, 404);
    }

    #[test]
    fn tool_call_math_parse_valid_latex() {
        let resp = tool_call("math_parse", &json!({"latex": "x^2"}));
        assert_eq!(resp.status, 200);
        assert!(resp.body["tree"].is_string());
    }

    #[test]
    fn tool_call_render_page_out_of_range() {
        // Create a minimal PDF with one page, then request page 5.
        let dir = std::env::temp_dir().join(format!("pagella-serve-oor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("one.pdf");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}",
                objects.len() + 1,
                xref_offset
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(b"%%EOF\n");
        std::fs::write(&path, &pdf).expect("write pdf");
        // Page 5 is out of range.
        let resp = tool_call(
            "render_page",
            &json!({"path": path.to_str().unwrap(), "page": 5}),
        );
        assert_eq!(resp.status, 400);
        // Page 0 is invalid.
        let resp = tool_call(
            "render_page",
            &json!({"path": path.to_str().unwrap(), "page": 0}),
        );
        assert_eq!(resp.status, 400);
    }

    #[test]
    fn mcp_request_unknown_method_and_invalid_json() {
        let resp = mcp_request(&json!({"method": "bogus", "id": 1}));
        assert_eq!(resp.status, 404);
        // Invalid JSON via handle_request.
        let req = HttpRequest {
            method: "POST".to_owned(),
            path: "/mcp".to_owned(),
            body: b"not json".to_vec(),
            authorization: None,
        };
        let resp = handle_request(&req);
        assert_eq!(resp.status, 400);
    }

    #[test]
    fn handle_request_invalid_tool_json() {
        let req = HttpRequest {
            method: "POST".to_owned(),
            path: "/tool".to_owned(),
            body: b"not json".to_vec(),
            authorization: None,
        };
        let resp = handle_request(&req);
        assert_eq!(resp.status, 400);
    }

    #[test]
    fn bearer_token_gates_non_health_endpoints() {
        let health =
            handle_request_with_token(&request_with_auth("GET", "/health", "", None), Some("tok"));
        assert_eq!(health.status, 200);
        let denied = handle_request_with_token(
            &request_with_auth("GET", "/commands", "", None),
            Some("tok"),
        );
        assert_eq!(denied.status, 401);
        let wrong = handle_request_with_token(
            &request_with_auth("GET", "/commands", "", Some("Bearer nope")),
            Some("tok"),
        );
        assert_eq!(wrong.status, 401);
        let allowed = handle_request_with_token(
            &request_with_auth("GET", "/commands", "", Some("Bearer tok")),
            Some("tok"),
        );
        assert_eq!(allowed.status, 200);
        let no_token_required =
            handle_request_with_token(&request_with_auth("GET", "/commands", "", None), None);
        assert_eq!(no_token_required.status, 200);
    }
}
