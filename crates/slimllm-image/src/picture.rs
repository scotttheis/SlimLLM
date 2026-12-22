//! Reference pictures (the image design notes `References`): open, turn upright, shrink, encode PNG.

use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, imageops::FilterType};

use crate::api::{RefPicture, Size};
use crate::error::{ImageError, Result};

pub(crate) const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_PIXELS: u64 = 100_000_000;
const MIN_BUDGET: u64 = 1_048_576;

fn bad(name: &str, reason: &str) -> ImageError {
    ImageError::BadPicture {
        name: name.to_string(),
        reason: reason.to_string(),
    }
}

/// Opens the file the person added and prepares it for the engine.
pub fn read_reference(path: &Path, output: Size) -> Result<RefPicture> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let len = std::fs::metadata(path)
        .map_err(|_| bad(&name, "cannot be read"))?
        .len();
    if len > MAX_BYTES {
        return Err(bad(&name, "too big"));
    }
    let bytes = std::fs::read(path).map_err(|_| bad(&name, "cannot be read"))?;
    read_reference_bytes(&bytes, &name, output)
}

/// Same as [`read_reference`] for bytes already in memory.
pub fn read_reference_bytes(bytes: &[u8], name: &str, output: Size) -> Result<RefPicture> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(bad(name, "too big"));
    }
    let not_picture = || bad(name, "not a PNG, JPEG or WebP picture");
    let damaged = |_| bad(name, "damaged");
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| not_picture())?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err(not_picture());
    }
    let mut decoder = reader.into_decoder().map_err(damaged)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(bad(name, "too big"));
    }
    let orientation = decoder.orientation().map_err(damaged)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(damaged)?;
    img.apply_orientation(orientation);

    let target = target_size(img.width(), img.height(), output);
    if (target.width, target.height) != (img.width(), img.height()) {
        img = img.resize_exact(target.width, target.height, FilterType::Lanczos3);
    }
    let img = if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|_| bad(name, "damaged"))?;
    Ok(RefPicture { png, size: target })
}

/// Nearest multiple of 32 (ties go up), at least 32, no upper limit.
fn nearest32(v: u32) -> u32 {
    (v.saturating_add(16) / 32 * 32).max(32)
}

fn floor32(v: f64) -> u32 {
    // Values here are small positive numbers; the cast cannot overflow.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (v / 32.0).floor() as u32;
    (n * 32).max(32)
}

/// Sides rounded to 32, shrunk to the pixel budget, never enlarged.
fn target_size(w: u32, h: u32, output: Size) -> Size {
    let budget = MIN_BUDGET.max(u64::from(output.width) * u64::from(output.height));
    let area = u64::from(w) * u64::from(h);
    if area <= budget {
        return Size {
            width: nearest32(w),
            height: nearest32(h),
        };
    }
    let scale = (budget as f64 / area as f64).sqrt();
    let (fw, fh) = (f64::from(w) * scale, f64::from(h) * scale);
    let rounded = Size {
        width: nearest32(fw.round() as u32),
        height: nearest32(fh.round() as u32),
    };
    if u64::from(rounded.width) * u64::from(rounded.height) <= budget {
        rounded
    } else {
        Size {
            width: floor32(fw),
            height: floor32(fh),
        }
    }
}

/// Shrinks a PNG so its longest side is at most `max_side` (never enlarges); returns PNG bytes.
/// A picture already small enough is returned unchanged.
pub fn downscale_png(png: &[u8], max_side: u32) -> Result<Vec<u8>> {
    let damaged = |_| bad("picture", "damaged");
    let img = image::load_from_memory_with_format(png, ImageFormat::Png).map_err(damaged)?;
    let longest = img.width().max(img.height());
    if longest <= max_side || max_side == 0 {
        return Ok(png.to_vec());
    }
    let scaled = img.resize(max_side, max_side, FilterType::Lanczos3);
    let mut out = Vec::new();
    scaled
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(damaged)?;
    Ok(out)
}

/// Standard base64 text of `bytes`, for MCP image content blocks.
#[must_use]
pub fn to_base64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Inverse of [`to_base64`]; `None` when the text is not valid base64.
#[must_use]
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}
