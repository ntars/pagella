// Package pagella is a cgo binding for the pagella C ABI (MB-06).
//
// Build the C library first: cargo build -p pagella-capi
package pagella

/*
#cgo CFLAGS: -I${SRCDIR}/../../include
#cgo LDFLAGS: -L${SRCDIR}/../../target/debug -lpagella_capi -Wl,-rpath,${SRCDIR}/../../target/debug
#include <stdlib.h>
#include "pagella.h"
*/
import "C"

import (
	"errors"
	"unsafe"
)

const errLen = 512

// Version returns the pagella version string.
func Version() string {
	return C.GoString(C.pagella_version())
}

// Text extracts text from a PDF file.
func Text(pdf string) (string, error) {
	cpdf := C.CString(pdf)
	defer C.free(unsafe.Pointer(cpdf))
	var errBuf [errLen]C.char
	ptr := C.pagella_text(cpdf, &errBuf[0], errLen)
	if ptr == nil {
		return "", errors.New(C.GoString(&errBuf[0]))
	}
	defer C.pagella_free(ptr)
	return C.GoString(ptr), nil
}

// Render renders one PDF page (1-based) to a PNG file.
func Render(pdf string, page uint32, dpi float64, outPng string) error {
	cpdf := C.CString(pdf)
	defer C.free(unsafe.Pointer(cpdf))
	cout := C.CString(outPng)
	defer C.free(unsafe.Pointer(cout))
	var errBuf [errLen]C.char
	if C.pagella_render(cpdf, C.uint32_t(page), C.double(dpi), cout, &errBuf[0], errLen) != 0 {
		return errors.New(C.GoString(&errBuf[0]))
	}
	return nil
}

// Convert converts a document (DOCX -> PDF) using the C ABI.
func Convert(input, output, format string) error {
	cin := C.CString(input)
	defer C.free(unsafe.Pointer(cin))
	cout := C.CString(output)
	defer C.free(unsafe.Pointer(cout))
	cfmt := C.CString(format)
	defer C.free(unsafe.Pointer(cfmt))
	var errBuf [errLen]C.char
	if C.pagella_convert(cin, cout, cfmt, &errBuf[0], errLen) != 0 {
		return errors.New(C.GoString(&errBuf[0]))
	}
	return nil
}
