//! Helpers for loading the recorded server answers.
#![allow(dead_code)]

pub fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {}: {e}", path.display()))
}

pub fn fixture_lines(name: &str) -> Vec<serde_json::Value> {
    fixture(name)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{name}: {e}")))
        .collect()
}

/// PSNR in dB between two PNG pictures, on RGB. Identical -> infinity; different sizes -> 0.
pub fn psnr(a_png: &[u8], b_png: &[u8]) -> f64 {
    let a = image::load_from_memory(a_png).unwrap_or_else(|e| panic!("psnr a: {e}"));
    let b = image::load_from_memory(b_png).unwrap_or_else(|e| panic!("psnr b: {e}"));
    let (a, b) = (a.to_rgb8(), b.to_rgb8());
    if a.dimensions() != b.dimensions() {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for (x, y) in a.as_raw().iter().zip(b.as_raw()) {
        let d = f64::from(*x) - f64::from(*y);
        sum += d * d;
    }
    if sum == 0.0 {
        return f64::INFINITY;
    }
    let mse = sum / a.as_raw().len() as f64;
    10.0 * (255.0f64 * 255.0 / mse).log10()
}

pub mod real;
