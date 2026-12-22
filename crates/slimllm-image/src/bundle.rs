//! The pinned image bundle (`image_models.toml`) and finding it on disk. Sizes only: files are
//! never opened or hashed here.

use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use slimllm_core::models::Kind;
use slimllm_core::models::places::{PlaceEntry, Places};

use crate::error::{ImageError, Result};

const QWEN_TURBO: &str = include_str!("../image_models_qwen.toml");
const QWEN_IMAGE: &str = include_str!("../image_models.toml");
const KLEIN: &str = include_str!("../image_models_macos.toml");

/// Memory sizes the picture picks change at (a card reports a little under its name).
const FROM_8_GB: u64 = 7_500;
const FROM_12_GB: u64 = 11_000;
const FROM_16_GB: u64 = 15_000;

/// Another size of a bundle's picture model, pinned in the bundle's repository.
struct Quant {
    id: &'static str,
    name: &'static str,
    file: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const TURBO_QUANTS: [Quant; 2] = [
    Quant {
        id: "qwen-image-2.1-turbo-q6",
        name: "Qwen-Image 2.1 Turbo (Q6)",
        file: "qwen-image-2.1-turbo-Q6_K.gguf",
        bytes: 6271551296,
        sha256: "f4560fb47ad863ffed7e32737d3c42988c44bd0c459606777d7ffe2e895d0a70",
    },
    Quant {
        id: "qwen-image-2.1-turbo-q4km",
        name: "Qwen-Image 2.1 Turbo (Q4)",
        file: "qwen-image-2.1-turbo-Q4_K_M.gguf",
        bytes: 4199565120,
        sha256: "8940e8b522af886e0c0f5afddf720e82dd223cb9a43580b5f61c4d740452ac20",
    },
];

const OMNI_QUANTS: [Quant; 2] = [
    Quant {
        id: "qwen-image-2.1-omni-q8-turbo8",
        name: "Qwen-Image 2.1 Omni (Q8)",
        file: "qwen-image-2.1-step90000-Q8_0.gguf",
        bytes: 7687183136,
        sha256: "58ab4d7baaa58ad7bdda18e6aafc22eebce1f494932d08c34667b88ab4fee5ca",
    },
    Quant {
        id: "qwen-image-2.1-omni-q6-turbo8",
        name: "Qwen-Image 2.1 Omni (Q6)",
        file: "qwen-image-2.1-step90000-Q6_K.gguf",
        bytes: 5996878624,
        sha256: "8502230f8b8d2a4cdb2946f7454778267c1f57827db875abade580b9b49bbc12",
    },
];

/// Every role the catalog may use; anything else is a catalog error.
const KNOWN_ROLES: [&str; 14] = [
    "transformer",
    "turbo-lora-8step",
    "text-encoder",
    "text-encoder-index",
    "text-encoder-config",
    "vae",
    "vae-config",
    "scheduler-config",
    "transformer-config",
    "pipeline-index",
    "tokenizer",
    "processor",
    "llm-vision",
    "unused",
];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub id: String,
    pub name: String,
    pub total_gb: f64,
    pub generation: Generation,
    #[serde(rename = "part")]
    pub parts: Vec<Part>,
}

/// The fixed settings sent with every picture.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Generation {
    pub sampler: String,
    pub steps: u32,
    pub custom_sigmas: Vec<f32>,
    pub txt_cfg: f32,
    pub lora_file: String,
    pub lora_multiplier: f32,
    /// Sent only when not empty.
    #[serde(default)]
    pub negative_prompt: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub role: String,
    pub repo: String,
    pub revision: String,
    /// Relative to the bundle folder.
    pub path: String,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
    pub licence: String,
}

impl Catalog {
    /// The catalog shipped with this build.
    pub fn built_in() -> Result<Catalog> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            Catalog::parse(KLEIN)
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        Self::qwen_image()
    }

    /// Every picture model this build can download, one for each pick and memory size.
    pub fn shipped() -> Result<Vec<Catalog>> {
        let turbo = Catalog::parse(QWEN_TURBO)?;
        let omni = Self::qwen_image()?;
        let smaller = |table: &[Quant], base: &Catalog| -> Vec<Catalog> {
            table
                .iter()
                .map(|quant| base.with_transformer(quant))
                .collect()
        };
        let turbo_smaller = smaller(&TURBO_QUANTS, &turbo);
        let omni_larger = smaller(&OMNI_QUANTS, &omni);
        let mut all = vec![turbo, omni, Catalog::parse(KLEIN)?];
        all.extend(turbo_smaller);
        all.extend(omni_larger);
        Ok(all)
    }

    /// The same bundle with another size of its picture model.
    fn with_transformer(&self, quant: &Quant) -> Catalog {
        let mut catalog = self.clone();
        catalog.id = quant.id.to_owned();
        catalog.name = quant.name.to_owned();
        for part in catalog.parts.iter_mut().filter(|p| p.role == "transformer") {
            part.path = quant.file.to_owned();
            part.url = format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                part.repo, part.revision, quant.file
            );
            catalog.total_gb += (quant.bytes as f64 - part.bytes as f64) / 1e9;
            part.bytes = quant.bytes;
            part.sha256 = quant.sha256.to_owned();
        }
        catalog
    }

    /// The regular (not uncensored) picture model for a computer with this much memory.
    pub fn regular(vram_mib: Option<u64>) -> Result<Catalog> {
        Self::pick(match vram_mib.unwrap_or(0) {
            mib if mib >= FROM_16_GB => "qwen-image-2.1-turbo-q8",
            mib if mib >= FROM_12_GB => "qwen-image-2.1-turbo-q6",
            mib if mib >= FROM_8_GB => "qwen-image-2.1-turbo-q4km",
            _ => "flux2-klein-4b-q4",
        })
    }

    /// The uncensored picture model for a computer with this much memory.
    pub fn uncensored(vram_mib: Option<u64>) -> Result<Catalog> {
        Self::pick(match vram_mib.unwrap_or(0) {
            mib if mib >= FROM_16_GB => "qwen-image-2.1-omni-q8-turbo8",
            mib if mib >= FROM_12_GB => "qwen-image-2.1-omni-q6-turbo8",
            _ => "qwen-image-2.1-omni-q4km-turbo8",
        })
    }

    fn pick(id: &str) -> Result<Catalog> {
        Self::by_id(id).ok_or_else(|| ImageError::Store(format!("no picture model '{id}'")))
    }

    /// The shipped model with this id, if there is one.
    #[must_use]
    pub fn by_id(id: &str) -> Option<Catalog> {
        Self::shipped().ok()?.into_iter().find(|c| c.id == id)
    }

    /// The Qwen-Image bundle also supplies the encoder and VAE used by Improve.
    pub(crate) fn qwen_image() -> Result<Catalog> {
        Catalog::parse(QWEN_IMAGE)
    }

    pub fn parse(text: &str) -> Result<Catalog> {
        let catalog: Catalog = toml::from_str(text)
            .map_err(|e| ImageError::Store(format!("image_models.toml: {e}")))?;
        catalog.check()?;
        Ok(catalog)
    }

    fn check(&self) -> Result<()> {
        let bad = |msg: String| Err(ImageError::Store(format!("image_models.toml: {msg}")));
        if self.id.is_empty() || self.id.contains(['/', '\\']) {
            return bad(format!("bad id '{}'", self.id));
        }
        for part in &self.parts {
            if !KNOWN_ROLES.contains(&part.role.as_str()) {
                return bad(format!("unknown role '{}'", part.role));
            }
            if !safe_relative(&part.path) {
                return bad(format!("unsafe path '{}'", part.path));
            }
        }
        for role in ["transformer", "vae", "text-encoder"] {
            if !self.parts.iter().any(|p| p.role == role) {
                return bad(format!("no part with role '{role}'"));
            }
        }
        if !self.generation.lora_file.is_empty()
            && !self
                .parts
                .iter()
                .any(|p| p.role == "turbo-lora-8step" && p.path == self.generation.lora_file)
        {
            return bad("lora_file is not a part".into());
        }
        Ok(())
    }

    fn first(&self, role: &str) -> Result<&Part> {
        self.parts
            .iter()
            .find(|p| p.role == role)
            .ok_or_else(|| ImageError::Store(format!("image_models.toml: no part '{role}'")))
    }
}

/// A non-empty path that stays inside the folder it is joined to.
pub(crate) fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// An installed bundle with resolved paths.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageBundle {
    pub id: String,
    pub dir: PathBuf,
    pub diffusion_model: PathBuf,
    pub vae: PathBuf,
    /// Text encoder, either a GGUF file or a folder of shards.
    pub llm: PathBuf,
    pub llm_vision: Option<PathBuf>,
    pub lora_dir: PathBuf,
    pub lora_file: String,
    pub generation: Generation,
}

/// Finds the built-in bundle under `models_dir` (`<models_dir>/<id>`).
pub fn find_bundle(models_dir: &Path) -> Result<ImageBundle> {
    find_in(&Catalog::built_in()?, models_dir)
}

/// The registered place of the built-in bundle (found in another app's folder): a Image
/// place whose folder is named like the catalog id and is complete.
pub(crate) fn registered_place<'a>(
    catalog: &Catalog,
    places: &'a Places,
) -> Option<&'a PlaceEntry> {
    let place = places.get(&catalog.id).filter(|p| p.kind == Kind::Image)?;
    let parent = place.path.parent()?;
    (place.path.file_name()? == catalog.id.as_str() && find_in(catalog, parent).is_ok())
        .then_some(place)
}

/// Finds the installed bundle now: the registered place first, then `images_dir` (`[images]
/// models_dir`), then `default_dir` (the legacy `<models folder>/Image` folder).
pub fn locate_bundle(
    images_dir: &Path,
    default_dir: &Path,
    data_dir: &Path,
) -> Result<ImageBundle> {
    let catalog = Catalog::built_in()?;
    locate_in(&catalog, &Places::load(data_dir), images_dir, default_dir)
}

/// The model used when none was chosen: the platform's own when it is already on this PC,
/// else the regular one for this computer.
pub(crate) fn default_id(images_dir: &Path, default_dir: &Path, data_dir: &Path) -> String {
    let places = Places::load(data_dir);
    static VRAM: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let vram = *VRAM.get_or_init(slimllm_core::setup::gpu_total_mib);
    let (Ok(regular), Ok(uncensored)) = (Catalog::regular(vram), Catalog::uncensored(vram)) else {
        return String::new();
    };
    // Whatever is already here is used before asking for a download.
    let installed = |c: &Catalog| locate_in(c, &places, images_dir, default_dir).is_ok();
    if installed(&regular) {
        return regular.id;
    }
    if installed(&uncensored) {
        return uncensored.id;
    }
    match Catalog::built_in() {
        Ok(own) if installed(&own) => own.id,
        _ => regular.id,
    }
}

/// [`locate_bundle`] with a catalog and a places registry that are already loaded.
pub(crate) fn locate_in(
    catalog: &Catalog,
    places: &Places,
    images_dir: &Path,
    default_dir: &Path,
) -> Result<ImageBundle> {
    if let Some(parent) = registered_place(catalog, places).and_then(|p| p.path.parent())
        && let Ok(bundle) = find_in(catalog, parent)
    {
        return Ok(bundle);
    }
    find_in(catalog, images_dir).or_else(|_| find_in(catalog, default_dir))
}

pub(crate) fn find_in(catalog: &Catalog, models_dir: &Path) -> Result<ImageBundle> {
    let dir = models_dir.join(&catalog.id);
    if !dir.is_dir() {
        return Err(ImageError::NeedsModel);
    }
    for part in &catalog.parts {
        match std::fs::metadata(dir.join(&part.path)) {
            Ok(m) if m.is_file() && m.len() >= part.bytes => {}
            _ => return Err(ImageError::NeedsModel),
        }
    }
    let encoder = catalog.first("text-encoder")?;
    let encoder_path = Path::new(&encoder.path);
    let llm = if encoder_path.extension().is_some_and(|ext| ext == "gguf") {
        dir.join(encoder_path)
    } else {
        dir.join(encoder_path.parent().unwrap_or_else(|| Path::new("")))
    };
    let llm_vision = catalog
        .parts
        .iter()
        .find(|p| p.role == "llm-vision")
        .map(|p| dir.join(&p.path));
    Ok(ImageBundle {
        id: catalog.id.clone(),
        diffusion_model: dir.join(&catalog.first("transformer")?.path),
        vae: dir.join(&catalog.first("vae")?.path),
        llm,
        llm_vision,
        lora_dir: dir.clone(),
        lora_file: catalog.generation.lora_file.clone(),
        generation: catalog.generation.clone(),
        dir,
    })
}

#[cfg(test)]
#[path = "bundle_tests.rs"]
mod bundle_tests;
