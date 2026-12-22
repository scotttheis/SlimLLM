// The icon drawing, plain Rust with no dependencies: the window icon (app_icon.rs) and the
// exe icon (slimllm-cli/build.rs) both include this file, so they always match.

/// RGBA bytes of a `size` x `size` icon.
pub(crate) fn pixels(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    // Three bars: (center x, half height) as fractions of the size.
    let bars = [(0.33_f32, 0.15_f32), (0.5, 0.25), (0.67, 0.19)];
    let bar_half_width = 0.055 * s;
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Background: rounded square with a small margin.
            let margin = 0.06 * s;
            let radius = 0.23 * s;
            let d_bg = rounded_box(
                px,
                py,
                s / 2.0,
                s / 2.0,
                s / 2.0 - margin,
                s / 2.0 - margin,
                radius,
            );
            let bg_alpha = coverage(d_bg);
            let t = py / s;
            let top = [70.0, 160.0, 255.0];
            let bottom = [0.0, 92.0, 214.0];
            let mut rgb = top;
            for (channel, end) in rgb.iter_mut().zip(bottom) {
                *channel += (end - *channel) * t;
            }
            // White bars on top.
            let mut white = 0.0_f32;
            for (cx, half) in bars {
                let d = rounded_box(
                    px,
                    py,
                    cx * s,
                    s / 2.0,
                    bar_half_width,
                    half * s,
                    bar_half_width,
                );
                white = white.max(coverage(d));
            }
            for channel in &mut rgb {
                *channel += (255.0 - *channel) * white;
            }
            out.extend_from_slice(&[
                rgb[0].round().clamp(0.0, 255.0) as u8,
                rgb[1].round().clamp(0.0, 255.0) as u8,
                rgb[2].round().clamp(0.0, 255.0) as u8,
                (bg_alpha * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// Signed distance from a point to a rounded box (negative inside).
fn rounded_box(px: f32, py: f32, cx: f32, cy: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let r = r.min(half_w).min(half_h);
    let qx = (px - cx).abs() - (half_w - r);
    let qy = (py - cy).abs() - (half_h - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// Pixel coverage for a signed distance: one pixel of smooth edge.
fn coverage(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}
