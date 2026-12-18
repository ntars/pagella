#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(document) = pagella_pdf::Document::open(data.to_vec()) {
        let _ = document.pages();
    }
});
