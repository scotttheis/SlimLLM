//! Rename, delete and export for a stored conversation (the image design notes `## Store`).
//! Blocking; callers use `spawn_blocking`. Stored files are only read.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::error::{ImageError, Result};
use crate::store::Store;
use crate::store_types::TurnStatus;

fn store_err(text: &str) -> ImageError {
    ImageError::Store(text.to_string())
}

#[derive(Clone, Copy)]
enum Format {
    Png,
    Jpeg,
    WebP,
}

fn format_of(target: &Path) -> Result<Format> {
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => Ok(Format::Png),
        Some("jpg" | "jpeg") => Ok(Format::Jpeg),
        Some("webp") => Ok(Format::WebP),
        _ => Err(ImageError::BadRequest("Use .png, .jpg or .webp.".into())),
    }
}

fn bad(reason: impl ToString) -> ImageError {
    ImageError::Store(format!(
        "Could not convert the picture: {}",
        reason.to_string()
    ))
}

fn encode(png: &[u8], format: Format) -> Result<Vec<u8>> {
    if matches!(format, Format::Png) {
        return Ok(png.to_vec());
    }
    let rgba = image::load_from_memory(png).map_err(bad)?.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = Vec::new();
    if matches!(format, Format::WebP) {
        WebPEncoder::new_lossless(&mut out)
            .write_image(rgba.as_raw(), w, h, ExtendedColorType::Rgba8)
            .map_err(bad)?;
        return Ok(out);
    }
    // JPEG has no alpha: flatten on white.
    let mut rgb = Vec::with_capacity(rgba.as_raw().len() / 4 * 3);
    for px in rgba.pixels() {
        let a = u32::from(px.0[3]);
        for c in &px.0[..3] {
            let v = (u32::from(*c) * a + 255 * (255 - a) + 127) / 255;
            rgb.push(u8::try_from(v.min(255)).unwrap_or(255));
        }
    }
    JpegEncoder::new_with_quality(&mut out, 95)
        .write_image(&rgb, w, h, ExtendedColorType::Rgb8)
        .map_err(bad)?;
    Ok(out)
}

impl Store {
    /// Changes the title. An empty title is refused.
    pub fn rename(&self, id: &str, title: &str) -> Result<()> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(store_err("The title cannot be empty."));
        }
        self.update(id, |c| {
            c.title.clone_from(&title);
            Ok(())
        })
    }

    /// Removes the conversation folder. Only on the person's explicit request.
    pub fn delete(&self, id: &str, running: bool) -> Result<()> {
        let folder = self.folder(id)?;
        if running {
            return Err(store_err("A picture is being made in this conversation."));
        }
        if !folder.join("conversation.json").is_file() {
            return Err(store_err("That conversation does not exist."));
        }
        fs::remove_dir_all(&folder)?;
        Ok(())
    }

    /// Writes a copy of a finished picture to `target` (`.png` bytes as stored, `.jpg`
    /// quality 95 on white, `.webp` lossless). `turn` defaults to the latest finished one.
    /// Returns the number of bytes written.
    pub fn export(
        &self,
        id: &str,
        turn: Option<&str>,
        target: &Path,
        overwrite: bool,
    ) -> Result<u64> {
        let format = format_of(target)?;
        let conversation = self.open(id, &|_| false, true)?;
        let found = match turn {
            Some(t) => conversation.turns.iter().find(|x| x.id == t),
            None => conversation.latest_result(),
        };
        let file = match found {
            Some(t) if t.status == TurnStatus::Done => t.result.as_ref().map(|r| r.file.clone()),
            Some(_) => None,
            None if turn.is_none() => None,
            None => return Err(store_err("There is no such picture in this conversation.")),
        }
        .ok_or_else(|| store_err("There is no finished picture to save."))?;
        if target.exists() && !overwrite {
            return Err(store_err("That file already exists."));
        }
        match target.parent() {
            Some(p) if !p.as_os_str().is_empty() && !p.is_dir() => {
                return Err(store_err("The folder to save in does not exist."));
            }
            _ => {}
        }
        if self.owns(target) {
            return Err(store_err(
                "Choose a folder outside SlimLLM's own picture storage.",
            ));
        }
        let png = fs::read(self.picture_path(id, &file)?)?;
        let bytes = encode(&png, format)?;
        // A random name, created new: the person's folder may hold any other file.
        let mut tmp = target.as_os_str().to_os_string();
        tmp.push(format!(".{}.tmp", hex::encode(rand::random::<[u8; 4]>())));
        let tmp = PathBuf::from(tmp);
        let mut out = fs::File::create_new(&tmp)?;
        let written = out.write_all(&bytes).and_then(|()| out.sync_all());
        drop(out);
        let placed = match written {
            Ok(()) if target.exists() && !overwrite => Err(store_err("That file already exists.")),
            Ok(()) => fs::rename(&tmp, target).map_err(ImageError::from),
            Err(e) => Err(ImageError::from(e)),
        };
        if placed.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        placed?;
        Ok(bytes.len() as u64)
    }
}
