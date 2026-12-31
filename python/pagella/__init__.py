"""Python (ctypes) binding for the pagella C ABI (MB-06).

Usage:
    import pagella
    print(pagella.version())
    print(pagella.text("input.pdf")[:40])
    pagella.render("input.pdf", 1, 72.0, "page.png")
    pagella.convert("input.docx", "out.pdf", "pdf")
"""
from __future__ import annotations

import ctypes
import os
from pathlib import Path

__all__ = ["version", "text", "render", "convert"]


def _library() -> ctypes.CDLL:
    env = os.environ.get("PAGELLA_CAPI_LIB")
    if env:
        return ctypes.CDLL(env)
    root = Path(__file__).resolve().parent.parent.parent
    candidates = []
    for profile in ("debug", "release"):
        base = root / "target" / profile
        candidates.extend([base / "libpagella_capi.dylib", base / "libpagella_capi.so"])
    for candidate in candidates:
        if candidate.exists():
            return ctypes.CDLL(str(candidate))
    raise OSError("pagella_capi library not found; run: cargo build -p pagella-capi")


_lib = _library()
_lib.pagella_version.restype = ctypes.c_char_p
_lib.pagella_text.restype = ctypes.c_void_p
_lib.pagella_text.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_size_t]
_lib.pagella_free.argtypes = [ctypes.c_void_p]
_lib.pagella_free.restype = None
_lib.pagella_render.restype = ctypes.c_int
_lib.pagella_render.argtypes = [
    ctypes.c_char_p,
    ctypes.c_uint32,
    ctypes.c_double,
    ctypes.c_char_p,
    ctypes.c_char_p,
    ctypes.c_size_t,
]
_lib.pagella_convert.restype = ctypes.c_int
_lib.pagella_convert.argtypes = [
    ctypes.c_char_p,
    ctypes.c_char_p,
    ctypes.c_char_p,
    ctypes.c_char_p,
    ctypes.c_size_t,
]

_ERR_LEN = 512


def version() -> str:
    """Return the pagella version string."""
    return _lib.pagella_version().decode("utf-8")


def text(pdf_path: str) -> str:
    """Extract text from a PDF; raises RuntimeError on failure."""
    err = ctypes.create_string_buffer(_ERR_LEN)
    ptr = _lib.pagella_text(str(pdf_path).encode(), err, _ERR_LEN)
    if not ptr:
        raise RuntimeError(err.value.decode("utf-8", "replace"))
    try:
        return ctypes.string_at(ptr).decode("utf-8", "replace")
    finally:
        _lib.pagella_free(ptr)


def render(pdf_path: str, page: int, dpi: float, out_png: str) -> None:
    """Render a 1-based PDF page to PNG; raises RuntimeError on failure."""
    err = ctypes.create_string_buffer(_ERR_LEN)
    rc = _lib.pagella_render(
        str(pdf_path).encode(), int(page), float(dpi), str(out_png).encode(), err, _ERR_LEN
    )
    if rc != 0:
        raise RuntimeError(err.value.decode("utf-8", "replace"))


def convert(input_path: str, output_path: str, fmt: str = "pdf") -> None:
    """Convert a document (DOCX -> PDF); raises RuntimeError on failure."""
    err = ctypes.create_string_buffer(_ERR_LEN)
    rc = _lib.pagella_convert(
        str(input_path).encode(), str(output_path).encode(), fmt.encode(), err, _ERR_LEN
    )
    if rc != 0:
        raise RuntimeError(err.value.decode("utf-8", "replace"))
