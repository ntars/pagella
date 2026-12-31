#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
        return;
    };
    let _ = pagella_oracle::diff::score_row(&value);
    for kind in ["docx", "xlsx", "pptx"] {
        let _ = pagella_oracle::diff::diff_report(kind, &value, &value);
    }
});
