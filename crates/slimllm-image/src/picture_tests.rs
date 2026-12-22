use std::path::PathBuf;

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

use crate::{ImageError, Size, picture::*};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn out() -> Size {
    Size {
        width: 1024,
        height: 1024,
    }
}

fn decode(png: &[u8]) -> DynamicImage {
    image::load_from_memory_with_format(png, ImageFormat::Png).unwrap()
}

fn png_of(w: u32, h: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, Rgb([10, 20, 30])));
    let mut v = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut v), ImageFormat::Png)
        .unwrap();
    v
}

#[test]
fn rotated_jpg_is_upright_with_red_top_left() {
    let r = read_reference(&fixture("photo_rotated.jpg"), out()).unwrap();
    assert!(r.size.width < r.size.height);
    assert_eq!((r.size.width % 32, r.size.height % 32), (0, 0));
    let img = decode(&r.png).to_rgb8();
    assert_eq!((img.width(), img.height()), (r.size.width, r.size.height));
    let p = img.get_pixel(10, 10);
    assert!(p[0] > 180 && p[1] < 80 && p[2] < 80, "{p:?}");
}

#[test]
fn alpha_is_kept() {
    let r = read_reference(&fixture("alpha.png"), out()).unwrap();
    let img = decode(&r.png);
    assert!(img.color().has_alpha());
    let img = img.to_rgba8();
    let (w, h) = (img.width(), img.height());
    assert_eq!(img.get_pixel(w / 8, h / 2)[3], 0);
    let a = img.get_pixel(w * 7 / 8, h / 2)[3];
    assert!((118..=138).contains(&a), "{a}");
}

#[test]
fn big_picture_shrinks_to_one_megapixel() {
    let r = read_reference_bytes(&png_of(4000, 3000), "big.png", out()).unwrap();
    assert!(u64::from(r.size.width) * u64::from(r.size.height) <= 1_048_576);
    let shape = f64::from(r.size.width) / f64::from(r.size.height);
    assert!((shape / (4.0 / 3.0) - 1.0).abs() < 0.03, "{shape}");
    assert_eq!(decode(&r.png).width(), r.size.width);
}

#[test]
fn small_picture_is_not_enlarged() {
    let r = read_reference_bytes(&png_of(600, 400), "s.png", out()).unwrap();
    assert_eq!(
        r.size,
        Size {
            width: 608,
            height: 416
        }
    );
}

#[test]
fn odd_shapes_keep_their_shape() {
    let size_of = |w, h| {
        read_reference_bytes(&png_of(w, h), "o.png", out())
            .unwrap()
            .size
    };
    let s = |width, height| Size { width, height };
    assert_eq!(size_of(4000, 260), s(4000, 256));
    assert_eq!(size_of(100, 400), s(96, 416));
    assert_eq!(size_of(20, 20), s(32, 32));
}

#[test]
fn text_file_is_bad_picture() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.png");
    std::fs::write(&p, "hello, not a picture").unwrap();
    match read_reference(&p, out()) {
        Err(ImageError::BadPicture { name, reason }) => {
            assert_eq!(name, "x.png");
            assert!(reason.contains("not a PNG"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn huge_file_is_refused_unread() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("huge.png");
    let f = std::fs::File::create(&p).unwrap();
    f.set_len(51 * 1024 * 1024).unwrap();
    match read_reference(&p, out()) {
        Err(ImageError::BadPicture { reason, .. }) => assert_eq!(reason, "too big"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn downscale_shrinks_longest_side_and_keeps_small_pictures() {
    let big = downscale_png(&png_of(2048, 1024), 1024).unwrap();
    let img = decode(&big);
    assert_eq!((img.width(), img.height()), (1024, 512));
    let small = png_of(300, 200);
    assert_eq!(downscale_png(&small, 1024).unwrap(), small);
    assert!(downscale_png(b"nope", 1024).is_err());
}

#[test]
fn base64_round_trips() {
    let bytes = png_of(8, 8);
    assert_eq!(from_base64(&to_base64(&bytes)).unwrap(), bytes);
    assert!(from_base64("!!").is_none());
}
