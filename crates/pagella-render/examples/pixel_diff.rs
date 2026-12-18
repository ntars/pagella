//! Compares two PNG images (e.g. a reference render and a Pagella render).
//!
//! Usage: pixel_diff <reference.png> <actual.png> [channel-threshold]

use pagella_render::diff::compare_rgb;
use pagella_render::png::decode_rgb;

fn load(path: &str) -> Result<(usize, usize, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|error| format!("cannot read {path}: {error}"))?;
    decode_rgb(&bytes).ok_or_else(|| format!("cannot decode PNG {path}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: pixel_diff <reference.png> <actual.png> [channel-threshold]");
        std::process::exit(2);
    }
    let threshold: u8 = args
        .get(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(16);
    let (rw, rh, reference) = match load(&args[0]) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let (aw, ah, actual) = match load(&args[1]) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    if (rw, rh) != (aw, ah) {
        eprintln!("size mismatch: reference {rw}x{rh}, actual {aw}x{ah}");
        std::process::exit(3);
    }
    let Some(stats) = compare_rgb(rw, rh, &reference, &actual, threshold) else {
        eprintln!("cannot compare images");
        std::process::exit(1);
    };
    println!(
        "size={}x{} ssim={:.6} mean_abs_diff={:.3} changed_pixels={:.6} threshold={}",
        stats.width, stats.height, stats.ssim, stats.mean_abs_diff, stats.changed_ratio, threshold
    );
}
