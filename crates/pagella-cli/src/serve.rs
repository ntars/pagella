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
        other => error(404, format!("unknown tool `{other}`")),
    }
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
#[must_use]
pub fn handle_request(request: &HttpRequest) -> HttpResponse {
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
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body)?;
    Ok(HttpRequest { method, path, body })
}

/// Runs the loopback HTTP server until interrupted.
pub fn serve(port: u16) -> std::io::Result<()> {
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
        let response = handle_request(&request);
        let body = serde_json::to_vec(&response.body).unwrap_or_default();
        let reason = if response.status == 200 {
            "OK"
        } else if response.status == 400 {
            "Bad Request"
        } else {
            "Not Found"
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
                .is_some_and(|a| a.len() == 4)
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
}
