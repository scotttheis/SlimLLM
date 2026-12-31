//! Character files for the Assistant tab: reads VRM 1.0 and 0.x (a GLB with extra data) into
//! one [`Model`], and works out poses and faces. No drawing here; the window does that.

mod access;
mod bite;
mod blush;
mod build;
mod carry;
mod catalog;
mod constraint;
mod drive;
mod extras;
mod face;
pub mod faces;
mod feel;
mod female;
mod fingers;
mod fit;
mod flat;
mod fold;
mod gesture;
mod glb;
mod glide;
mod guard;
mod idle;
mod json;
mod legs;
mod limbs;
mod living;
pub mod look;
pub mod lookat;
mod materials;
mod materials_old;
mod model;
mod mood;
mod order;
mod outfit;
mod paint;
mod pinch;
mod place;
mod playing;
mod poise;
mod pose;
mod prop;
mod reach;
mod ready;
mod shell;
mod soft;
pub mod speech;
mod spring;
mod spring_read;
mod stance;
mod supple;
mod sway;
mod switches;
mod touch;
mod vrm;
mod vrma;

pub use blush::{BLUSH, Reds, add_blush, redness};
pub use catalog::{LISTS, catalog};
pub use feel::FEELINGS;
pub use flat::FlatFeet;
pub use gesture::{Gesture, Style};
pub use glam;
pub use idle::Idle;
pub use limbs::Limb;
pub use model::{
    AlphaMode, Expression, Info, Material, Model, Morph, Motion, Node, Outline, Override, Paint,
    Part, Shading, Skin, Texture, TextureRef, Tone, Toon, Transform, Wrap,
};
pub use mood::Mood;
pub use order::{Clip, Motion as Moves, Step};
pub use outfit::add_outfit;
pub use paint::painted;
pub use pose::{Bounds, Pose, face_weights};
pub use prop::add_hammer;
pub use ready::{READY, ready, ready_worn};
pub use spring::Travel;
pub use supple::{HOLDS, Held};
pub use sway::{Sway, sway};
pub use switches::{SWITCHES, Switches};
pub use vrma::read as read_vrma;

use std::path::Path;

/// Bigger files are refused.
pub const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;

/// Why a character file cannot be shown, in words for the person who chose it.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Reads a character file. Slow (pictures are unpacked): call it off the window's thread.
pub fn load(path: &Path) -> Result<Model> {
    let cannot = |error: std::io::Error| Error::new(format!("The file cannot be read: {error}"));
    let size = std::fs::metadata(path).map_err(cannot)?.len();
    if size > MAX_FILE_BYTES {
        return Err(Error::new(format!(
            "The file is {} MB; the limit is {} MB.",
            size / (1024 * 1024),
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    from_bytes(&std::fs::read(path).map_err(cannot)?)
}

pub fn from_bytes(bytes: &[u8]) -> Result<Model> {
    let (json, bin) = glb::split(bytes)?;
    let root = json::parse(json)?;
    build::model(&root, bin)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_alive;
#[cfg(test)]
mod tests_carry;
#[cfg(test)]
mod tests_drive;
#[cfg(test)]
mod tests_extras;
#[cfg(test)]
mod tests_faces;
#[cfg(test)]
mod tests_feel;
#[cfg(test)]
mod tests_fold;
#[cfg(test)]
mod tests_gesture;
#[cfg(test)]
mod tests_limbs;
#[cfg(test)]
mod tests_materials;
#[cfg(test)]
mod tests_outfit;
#[cfg(test)]
mod tests_place;
#[cfg(test)]
mod tests_ribs;
#[cfg(test)]
mod tests_spring;
#[cfg(test)]
mod tests_stance;
#[cfg(test)]
mod tests_supple;
