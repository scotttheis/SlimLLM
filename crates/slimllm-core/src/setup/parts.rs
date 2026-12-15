//! The pinned list of first-run parts (`parts.toml`, built into the program).

use std::sync::OnceLock;

use serde::Deserialize;

/// The whole parts list.
#[derive(Clone, Debug, Deserialize)]
pub struct Parts {
    pub format_version: u32,
    pub engine: EngineRelease,
    pub cuda: CudaRelease,
    pub image_engine: EngineRelease,
    #[serde(default, rename = "model")]
    pub models: Vec<StarterModel>,
}

/// The pinned llama.cpp release.
#[derive(Clone, Debug, Deserialize)]
pub struct EngineRelease {
    pub release: String,
    pub dir: String,
    pub licence: String,
    pub page: String,
    #[serde(default, rename = "asset")]
    pub assets: Vec<EngineAsset>,
}

/// NVIDIA's CUDA libraries for Audio on the graphics card (task 18.5).
#[derive(Clone, Debug, Deserialize)]
pub struct CudaRelease {
    pub version: String,
    pub dir: String,
    pub licence: String,
    pub page: String,
    /// The library files kept from the archives.
    pub files: Vec<String>,
    #[serde(default, rename = "asset")]
    pub assets: Vec<EngineAsset>,
}

/// One archive of the engine (or of the CUDA libraries) for one platform.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct EngineAsset {
    pub platform: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub urls: Vec<String>,
}

/// A chat model the first-run screen offers.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, serde::Serialize)]
pub struct StarterModel {
    pub id: String,
    pub name: String,
    pub about: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub url: String,
    pub licence: String,
    pub min_vram_mib: u64,
}

const PARTS_TOML: &str = include_str!("parts.toml");

/// The built-in parts list. It is checked by a test, so parsing cannot fail in a release.
#[must_use]
pub fn parts() -> &'static Parts {
    static PARTS: OnceLock<Parts> = OnceLock::new();
    PARTS.get_or_init(|| parse(PARTS_TOML).unwrap_or_else(|e| panic!("built-in parts.toml: {e}")))
}

pub(crate) fn parse(text: &str) -> Result<Parts, toml::de::Error> {
    toml::from_str(text)
}

/// This computer's platform name as `parts.toml` spells it.
#[must_use]
pub fn this_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Parts {
    /// The engine archives for this computer; empty when there is no automatic install for it.
    #[must_use]
    pub fn engine_assets(&self, platform: &str) -> Vec<&EngineAsset> {
        self.engine
            .assets
            .iter()
            .filter(|a| a.platform == platform)
            .collect()
    }

    /// The CUDA library archives for this computer; empty when there is no download for it.
    #[must_use]
    pub fn cuda_assets(&self, platform: &str) -> Vec<&EngineAsset> {
        self.cuda
            .assets
            .iter()
            .filter(|a| a.platform == platform)
            .collect()
    }

    /// The image engine archives for this computer; empty when there is no download for it.
    #[must_use]
    pub fn image_engine_assets(&self, platform: &str) -> Vec<&EngineAsset> {
        self.image_engine
            .assets
            .iter()
            .filter(|a| a.platform == platform)
            .collect()
    }

    #[must_use]
    pub fn model(&self, id: &str) -> Option<&StarterModel> {
        self.models.iter().find(|m| m.id.eq_ignore_ascii_case(id))
    }

    /// The largest starter model recommended for a card with `vram_mib` of memory; the
    /// smallest one when the size is unknown or below every model's minimum.
    #[must_use]
    pub fn recommended_model(&self, vram_mib: Option<u64>) -> Option<&StarterModel> {
        let fits = vram_mib.and_then(|vram| {
            self.models
                .iter()
                .filter(|m| m.min_vram_mib <= vram)
                .max_by_key(|m| m.min_vram_mib)
        });
        fits.or_else(|| self.models.iter().min_by_key(|m| m.min_vram_mib))
    }
}
