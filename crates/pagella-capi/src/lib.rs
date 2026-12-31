//! C ABI for Pagella (MB-06).
//!
//! Minimal C surface over the pure-Rust crates:
//! `pagella_version`, `pagella_text`, `pagella_render`, `pagella_convert`,
//! `pagella_free`. Strings are UTF-8; errors are written to a
//! caller-supplied `err_buf` (NUL-terminated) when it is non-null.
//!
//! NOTE: this crate deliberately does not inherit the workspace
//! `unsafe_code = "forbid"` lint, because an `extern "C"` surface requires
//! `unsafe` blocks (documented exception, see ADR 0003).

#![allow(unsafe_code)]
#![deny(missing_docs)]

use std::ffi::{CStr, CString, c_char};
use std::ptr;

fn c_string(text: String) -> *mut c_char {
    CString::new(text.replace('\0', " "))
        .map(CString::into_raw)
        .unwrap_or(ptr::null_mut())
}

/// Reads a NUL-terminated UTF-8 C string into an owned `String`.
///
/// # Safety
/// `ptr` must be null or point to a NUL-terminated C string.
unsafe fn read_c_str(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(ptr) };
    text.to_str().ok().map(str::to_owned)
}

/// Writes `message` into `err_buf` (NUL-terminated, truncated to `err_len`).
///
/// # Safety
/// `err_buf` must be null or writable for `err_len` bytes.
unsafe fn write_err(err_buf: *mut c_char, err_len: usize, message: &str) {
    if err_buf.is_null() || err_len == 0 {
        return;
    }
    let bytes = message.as_bytes();
    let count = bytes.len().min(err_len - 1);
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), err_buf as *mut u8, count);
        *err_buf.add(count) = 0;
    }
}

/// Returns the pagella version string (static, do not free).
#[must_use]
#[unsafe(no_mangle)]
pub extern "C" fn pagella_version() -> *const c_char {
    const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "\0");
    VERSION.as_ptr().cast::<c_char>()
}

/// Extracts text from a PDF file; returns a malloc'd C string (free with
/// `pagella_free`), or NULL on error (message in `err_buf`).
///
/// # Safety
/// `pdf_path` must be a valid NUL-terminated C string; `err_buf` must be
/// null or writable for `err_len` bytes.
#[must_use]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pagella_text(
    pdf_path: *const c_char,
    err_buf: *mut c_char,
    err_len: usize,
) -> *mut c_char {
    let Some(path) = (unsafe { read_c_str(pdf_path) }) else {
        unsafe { write_err(err_buf, err_len, "pdf_path is null or not UTF-8") };
        return ptr::null_mut();
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{path}: {error}")) };
            return ptr::null_mut();
        }
    };
    let document = match pagella_pdf::Document::open(bytes) {
        Ok(document) => document,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{path}: {error}")) };
            return ptr::null_mut();
        }
    };
    let pages = match pagella_pdf::text_extract::extract_text(&document) {
        Ok(pages) => pages,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &error.to_string()) };
            return ptr::null_mut();
        }
    };
    let mut out = String::new();
    for page in &pages {
        for span in &page.spans {
            out.push_str(&span.text);
        }
        out.push('\n');
    }
    c_string(out)
}

/// Renders one PDF page (1-based) to a PNG file. Returns 0 on success, -1 on
/// error (message in `err_buf`).
///
/// # Safety
/// All pointers must be null or valid C strings / writable buffers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pagella_render(
    pdf_path: *const c_char,
    page: u32,
    dpi: f64,
    out_png: *const c_char,
    err_buf: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(path) = (unsafe { read_c_str(pdf_path) }) else {
        unsafe { write_err(err_buf, err_len, "pdf_path is null or not UTF-8") };
        return -1;
    };
    let Some(out) = (unsafe { read_c_str(out_png) }) else {
        unsafe { write_err(err_buf, err_len, "out_png is null or not UTF-8") };
        return -1;
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{path}: {error}")) };
            return -1;
        }
    };
    let document = match pagella_pdf::Document::open(bytes) {
        Ok(document) => document,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{path}: {error}")) };
            return -1;
        }
    };
    let pages = match document.pages() {
        Ok(pages) => pages,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &error.to_string()) };
            return -1;
        }
    };
    let Some(target) = pages.get((page.max(1) as usize) - 1) else {
        unsafe { write_err(err_buf, err_len, &format!("page {page} is out of range")) };
        return -1;
    };
    let rendered = match pagella_render::render_page(&document, target, dpi) {
        Ok(rendered) => rendered,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &error.to_string()) };
            return -1;
        }
    };
    let png = pagella_render::png::encode_rgb(rendered.width, rendered.height, &rendered.rgb);
    match std::fs::write(&out, png) {
        Ok(()) => 0,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{out}: {error}")) };
            -1
        }
    }
}

/// Converts a document to `fmt` (currently only DOCX → PDF is supported).
/// Returns 0 on success, -1 on error (message in `err_buf`).
///
/// # Safety
/// All pointers must be null or valid C strings / writable buffers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pagella_convert(
    input: *const c_char,
    output: *const c_char,
    fmt: *const c_char,
    err_buf: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(input_path) = (unsafe { read_c_str(input) }) else {
        unsafe { write_err(err_buf, err_len, "input is null or not UTF-8") };
        return -1;
    };
    let Some(output_path) = (unsafe { read_c_str(output) }) else {
        unsafe { write_err(err_buf, err_len, "output is null or not UTF-8") };
        return -1;
    };
    let format = unsafe { read_c_str(fmt) }
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "pdf".to_owned())
        .to_ascii_lowercase();
    if format != "pdf" {
        unsafe {
            write_err(
                err_buf,
                err_len,
                &format!("unsupported convert format `{format}` (only pdf)"),
            )
        };
        return -1;
    }
    let bytes = match std::fs::read(&input_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{input_path}: {error}")) };
            return -1;
        }
    };
    let extension = std::path::Path::new(&input_path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ir = match extension.as_str() {
        "docx" => match pagella_docx::docx_to_ir(&bytes) {
            Ok(ir) => ir,
            Err(error) => {
                unsafe { write_err(err_buf, err_len, &error.to_string()) };
                return -1;
            }
        },
        other => {
            unsafe {
                write_err(
                    err_buf,
                    err_len,
                    &format!("unsupported convert input extension `{other}` (docx only)"),
                )
            };
            return -1;
        }
    };
    let pdf = match pagella_write::ir_to_pdf(&ir) {
        Ok(pdf) => pdf,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &error.to_string()) };
            return -1;
        }
    };
    match std::fs::write(&output_path, pdf) {
        Ok(()) => 0,
        Err(error) => {
            unsafe { write_err(err_buf, err_len, &format!("{output_path}: {error}")) };
            -1
        }
    }
}

/// Frees a string returned by `pagella_text` (no-op for NULL).
///
/// # Safety
/// `ptr` must be NULL or a pointer returned by `pagella_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pagella_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}
