//! The Improve model (`improve_models.toml`): one slower, better transformer that reuses the other
//! parts of the installed picture model. Sizes only: the file is never opened or hashed here.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use slimllm_core::models::places::Places;

use crate::bundle::{Catalog, Generation, ImageBundle, Part, locate_in, safe_relative};
use crate::error::{ImageError, Result};

const BUILT_IN: &str = include_str!("../improve_models.toml");

/// Least total graphics memory Improve is offered on, in MiB (23 GiB).
pub const IMPROVE_MIN_TOTAL_MIB: u32 = 23552;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImproveCatalog {
    pub id: String,
    pub name: String,
    pub total_gb: f64,
    /// The id of the bundle whose VAE and text encoder are used.
    pub uses_parts_of: String,
    pub generation: Generation,
    #[serde(rename = "part")]
    pub parts: Vec<Part>,
}

impl ImproveCatalog {
    /// The catalog shipped with this build.
    pub fn built_in() -> Result<ImproveCatalog> {
        ImproveCatalog::parse(BUILT_IN)
    }

    pub fn parse(text: &str) -> Result<ImproveCatalog> {
        let catalog: ImproveCatalog = toml::from_str(text).map_err(|e| bad(e.to_string()))?;
        catalog.check()?;
        Ok(catalog)
    }

    fn check(&self) -> Result<()> {
        if self.id.is_empty() || self.id.contains(['/', '\\']) {
            return Err(bad(format!("bad id '{}'", self.id)));
        }
        if self.uses_parts_of != Catalog::qwen_image()?.id {
            return Err(bad(format!("unknown bundle '{}'", self.uses_parts_of)));
        }
        let part = self.transformer()?;
        if !safe_relative(&part.path) {
            return Err(bad(format!("unsafe path '{}'", part.path)));
        }
        if !self.generation.lora_file.is_empty() {
            return Err(bad("lora_file must be empty".into()));
        }
        Ok(())
    }

    /// The only part.
    fn transformer(&self) -> Result<&Part> {
        match self.parts.as_slice() {
            [part] if part.role == "transformer" => Ok(part),
            _ => Err(bad("exactly one part, role 'transformer'".into())),
        }
    }

    /// The model file in the first of `roots` that holds it complete.
    pub(crate) fn find_file(&self, roots: &[&Path]) -> Result<PathBuf> {
        let part = self.transformer()?;
        roots
            .iter()
            .map(|root| root.join(&self.id).join(&part.path))
            .find(|file| {
                std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() >= part.bytes)
            })
            .ok_or(ImageError::NeedsImproveModel)
    }

    /// The installed picture model (`base`) with its transformer replaced by this one.
    pub(crate) fn locate_in(
        &self,
        base: &Catalog,
        places: &Places,
        images_dir: &Path,
        default_dir: &Path,
    ) -> Result<ImageBundle> {
        // Every size of the uncensored bundle has the encoder and VAE Improve needs.
        let base = locate_in(base, places, images_dir, default_dir).or_else(|error| {
            Catalog::shipped()?
                .iter()
                .filter(|other| other.id.starts_with("qwen-image-2.1-omni-"))
                .find_map(|other| locate_in(other, places, images_dir, default_dir).ok())
                .ok_or(error)
        })?;
        let beside = base.dir.parent().unwrap_or(images_dir);
        let diffusion_model = self.find_file(&[beside, images_dir, default_dir])?;
        Ok(ImageBundle {
            id: self.id.clone(),
            diffusion_model,
            generation: self.generation.clone(),
            ..base
        })
    }
}

fn bad(msg: String) -> ImageError {
    ImageError::Store(format!("improve_models.toml: {msg}"))
}

/// Finds what Improve needs now: the picture model (else `NeedsModel`), then the Improve file next
/// to it, in `images_dir` or in `default_dir` (else `NeedsImproveModel`).
pub fn locate_improve(
    images_dir: &Path,
    default_dir: &Path,
    data_dir: &Path,
) -> Result<ImageBundle> {
    ImproveCatalog::built_in()?.locate_in(
        &Catalog::qwen_image()?,
        &Places::load(data_dir),
        images_dir,
        default_dir,
    )
}

#[cfg(test)]
#[path = "improve_tests.rs"]
mod improve_tests;
