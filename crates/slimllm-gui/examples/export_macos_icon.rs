use std::error::Error;
use std::path::PathBuf;

mod icon_art {
    include!("../src/app_icon_art.rs");
}

fn main() -> Result<(), Box<dyn Error>> {
    let iconset = PathBuf::from(std::env::args_os().nth(1).ok_or("missing iconset folder")?);
    std::fs::create_dir_all(&iconset)?;
    for (name, size) in [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ] {
        let pixels = icon_art::pixels(size);
        let image = image::RgbaImage::from_raw(size, size, pixels)
            .ok_or_else(|| format!("could not make {size}x{size} icon"))?;
        image.save(iconset.join(name))?;
    }
    Ok(())
}
