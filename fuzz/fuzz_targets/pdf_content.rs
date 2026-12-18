#![no_main]

use libfuzzer_sys::fuzz_target;
use pagella_pdf::content::interpret_page;
use pagella_pdf::geom::{Color, Device, FillRule, Image, Matrix, Path, StrokeStyle, TextRun};
use pagella_pdf::{Document, Page};

struct NopDevice;

impl Device for NopDevice {
    fn fill_path(&mut self, _path: &Path, _rule: FillRule, _color: Color, _transform: &Matrix) {}
    fn stroke_path(&mut self, _path: &Path, _style: &StrokeStyle, _color: Color, _transform: &Matrix) {}
    fn clip_path(&mut self, _path: &Path, _rule: FillRule, _transform: &Matrix) {}
    fn draw_text(&mut self, _run: &TextRun) {}
    fn draw_image(&mut self, _image: &Image, _transform: &Matrix, _fill_color: Color) {}
}

fn tiny_pdf() -> Vec<u8> {
    let objects: [&str; 4] = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R >>",
        "<< /Length 3 >>\nstream\nq Q\nendstream",
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body.as_bytes());
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in &offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    pdf
}

fuzz_target!(|data: &[u8]| {
    let Ok(document) = Document::open(tiny_pdf()) else {
        return;
    };
    let Ok(pages) = document.pages() else {
        return;
    };
    if let Some(page) = pages.first() {
        let mut page: Page = page.clone();
        page.contents = vec![data.to_vec()];
        let mut device = NopDevice;
        let _ = interpret_page(&document, &page, &mut device);
    }
});
