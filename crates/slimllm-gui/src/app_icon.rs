//! The window and taskbar icon, drawn in code (no image file or image crate): a rounded
//! square in the accent blue with a soft vertical gradient and three white rounded bars,
//! a quiet nod to speech and to a "slim" model. Edges are anti-aliased with signed distances.

use eframe::egui::IconData;

include!("app_icon_art.rs");

/// Icon size in pixels (Windows scales it down for the title bar).
pub const SIZE: u32 = 256;

pub fn icon() -> IconData {
    IconData {
        rgba: pixels(SIZE),
        width: SIZE,
        height: SIZE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_transparent_corners_and_an_opaque_center() {
        let size = 64;
        let rgba = pixels(size);
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        let alpha = |x: u32, y: u32| rgba[((y * size + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(size / 2, size / 2), 255);
        // The middle bar is white at the center.
        let center = ((size / 2 * size + size / 2) * 4) as usize;
        assert_eq!(&rgba[center..center + 3], &[255, 255, 255]);
    }
}
