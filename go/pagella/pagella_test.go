package pagella

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const corpusPDF = "../../corpus/cn/x06/x06-001.pdf"

func TestVersion(t *testing.T) {
	if v := Version(); v == "" || !strings.HasPrefix(v, "1.") {
		t.Fatalf("unexpected version %q", v)
	}
}

func TestText(t *testing.T) {
	text, err := Text(corpusPDF)
	if err != nil {
		t.Fatalf("Text: %v", err)
	}
	if !strings.Contains(text, "Filter") {
		t.Fatalf("unexpected text %q", text)
	}
	if _, err := Text("/nonexistent-pagella.pdf"); err == nil {
		t.Fatal("expected an error for a missing file")
	}
}

func TestRenderAndConvert(t *testing.T) {
	dir := t.TempDir()
	png := filepath.Join(dir, "page.png")
	if err := Render(corpusPDF, 1, 72.0, png); err != nil {
		t.Fatalf("Render: %v", err)
	}
	if info, err := os.Stat(png); err != nil || info.Size() == 0 {
		t.Fatalf("render produced no PNG: %v", err)
	}
	pdf := filepath.Join(dir, "out.pdf")
	if err := Convert("../../corpus/realistic/docx/real-01.docx", pdf, "pdf"); err != nil {
		t.Fatalf("Convert: %v", err)
	}
	if info, err := os.Stat(pdf); err != nil || info.Size() == 0 {
		t.Fatalf("convert produced no PDF: %v", err)
	}
	if err := Convert("../../corpus/realistic/docx/real-01.docx", pdf, "docx"); err == nil {
		t.Fatal("expected an error for unsupported format")
	}
}
