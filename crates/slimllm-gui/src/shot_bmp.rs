//! Std-only BMP output for the in-window screenshot support.

use std::io::Write;
use std::path::Path;

use eframe::egui;

/// Writes `image` as a 24-bit bottom-up BMP.
pub fn write_bmp(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let bytes = bmp_bytes(image);
    let mut file = std::fs::File::create(path)?;
    file.write_all(&bytes)?;
    file.flush()
}

pub(crate) fn bmp_bytes(image: &egui::ColorImage) -> Vec<u8> {
    let [width, height] = image.size;
    let row = (width * 3).div_ceil(4) * 4;
    let data_len = row * height;
    let header_len = 14 + 40;
    let mut out = Vec::with_capacity(header_len + data_len);
    let u32le = |out: &mut Vec<u8>, v: usize| {
        out.extend_from_slice(&u32::try_from(v).unwrap_or(u32::MAX).to_le_bytes());
    };
    out.extend_from_slice(b"BM");
    u32le(&mut out, header_len + data_len);
    u32le(&mut out, 0);
    u32le(&mut out, header_len);
    u32le(&mut out, 40);
    u32le(&mut out, width);
    u32le(&mut out, height);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    u32le(&mut out, 0); // no compression
    u32le(&mut out, data_len);
    u32le(&mut out, 2835); // 72 dpi
    u32le(&mut out, 2835);
    u32le(&mut out, 0);
    u32le(&mut out, 0);
    for y in (0..height).rev() {
        let start = out.len();
        for pixel in &image.pixels[y * width..(y + 1) * width] {
            out.extend_from_slice(&[pixel.b(), pixel.g(), pixel.r()]);
        }
        out.resize(start + row, 0);
    }
    out
}
