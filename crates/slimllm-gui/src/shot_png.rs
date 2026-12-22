//! Std-only PNG output for the in-window screenshot support.

use std::io::Write;
use std::path::Path;

use eframe::egui;

pub(crate) fn write(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let bytes = png_bytes(image);
    let mut file = std::fs::File::create(path)?;
    file.write_all(&bytes)?;
    file.flush()
}

fn png_bytes(image: &egui::ColorImage) -> Vec<u8> {
    let [width, height] = image.size;
    let mut raw = Vec::with_capacity(height.saturating_mul(width.saturating_mul(4) + 1));
    for y in 0..height {
        raw.push(0);
        for pixel in &image.pixels[y * width..(y + 1) * width] {
            raw.extend_from_slice(&pixel.to_array());
        }
    }
    let compressed = zlib_store(&raw);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&u32::try_from(width).unwrap_or(u32::MAX).to_be_bytes());
    header.extend_from_slice(&u32::try_from(height).unwrap_or(u32::MAX).to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, *b"IHDR", &header);
    png_chunk(&mut out, *b"IDAT", &compressed);
    png_chunk(&mut out, *b"IEND", &[]);
    out
}

fn png_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let mut checksum = Vec::with_capacity(kind.len() + data.len());
    checksum.extend_from_slice(&kind);
    checksum.extend_from_slice(data);
    out.extend_from_slice(&crc32(&checksum).to_be_bytes());
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks = data.len().max(1).div_ceil(65_535);
    for (index, chunk) in data.chunks(65_535).enumerate() {
        out.push(u8::from(index + 1 == blocks));
        let len = u16::try_from(chunk.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 255, 255]);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
#[path = "shot_png_tests.rs"]
mod tests;
