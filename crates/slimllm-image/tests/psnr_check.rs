mod common;
use common::psnr;
use image::{ImageBuffer, ImageFormat, Rgb};
use std::io::Cursor;

fn png(w: u32, h: u32, v: u8) -> Vec<u8> {
    let img = ImageBuffer::from_pixel(w, h, Rgb([v, v, v]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).expect("encode");
    out.into_inner()
}

#[test]
fn psnr_identical_is_infinite() {
    assert_eq!(psnr(&png(8, 8, 10), &png(8, 8, 10)), f64::INFINITY);
}

#[test]
fn psnr_known_value() {
    // every sample off by 1: 10*log10(255^2) = 48.13 dB
    let value = psnr(&png(8, 8, 10), &png(8, 8, 11));
    assert!((value - 48.1308).abs() < 0.01, "{value}");
}

#[test]
fn psnr_different_size_is_zero() {
    assert_eq!(psnr(&png(8, 8, 10), &png(4, 4, 10)), 0.0);
}
