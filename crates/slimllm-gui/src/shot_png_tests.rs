use eframe::egui;

use super::{crc32, png_bytes};

#[test]
fn png_has_rgba_header_chunks_and_valid_checksums() {
    let color = egui::Color32::from_rgba_unmultiplied(255, 0, 0, 128);
    let image = egui::ColorImage::new([1, 1], vec![color]);
    let bytes = png_bytes(&image);
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(&bytes[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
    assert_eq!(&bytes[24..29], &[8, 6, 0, 0, 0]);
    assert_eq!(&bytes[bytes.len() - 8..bytes.len() - 4], b"IEND");
    assert!(bytes.windows(4).any(|chunk| chunk == b"IDAT"));
    let header_crc = u32::from_be_bytes(bytes[29..33].try_into().unwrap());
    assert_eq!(header_crc, crc32(&bytes[12..29]));
}
