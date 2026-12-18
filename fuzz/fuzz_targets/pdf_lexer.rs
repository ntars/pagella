#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let tokens = pagella_pdf::tokenize(data);
    let _ = tokens.len();
});
