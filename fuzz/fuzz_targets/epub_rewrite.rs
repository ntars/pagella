#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(document) = pagella_epub::epub_to_ir(data) {
        let _ = pagella_epub::ir_to_epub(&document);
    }
});
