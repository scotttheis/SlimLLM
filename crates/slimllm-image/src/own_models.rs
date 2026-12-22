//! Local split-weight models. Registration records paths to files the person already has.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::bundle::{Catalog, safe_relative};
use crate::{Generation, ImageBundle, ImageError, Result};

const MANIFEST: &str = "slimllm-image.toml";
const DISCOVERY_DEPTH: usize = 4;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LocalModel {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: Option<String>,
    diffusion_model: String,
    text_encoder: String,
    vae: String,
    vision_encoder: Option<String>,
    #[serde(default = "euler")]
    sampler: String,
    #[serde(default = "four")]
    steps: u32,
    #[serde(default = "one")]
    cfg: f32,
}

fn euler() -> String {
    "euler".into()
}

fn four() -> u32 {
    4
}

fn one() -> f32 {
    1.0
}

fn registry(data_dir: &Path) -> PathBuf {
    data_dir.join("images").join("local-models")
}

fn selection(data_dir: &Path) -> PathBuf {
    data_dir.join("images").join("selected-model.txt")
}

fn error(message: impl Into<String>) -> ImageError {
    ImageError::BadRequest(message.into())
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension(format!("tmp-{:016x}", rand::random::<u64>()));
    fs::create_dir_all(path.parent().expect("model registry file has a parent"))?;
    let result = fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    Ok(result?)
}

fn read_model(path: &Path) -> Option<LocalModel> {
    let model: LocalModel = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (path.file_stem()?.to_str()? == model.id).then_some(model)
}

#[must_use]
pub fn list(data_dir: &Path) -> Vec<LocalModel> {
    let mut models: Vec<_> = fs::read_dir(registry(data_dir))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()?.to_str()? == "json").then(|| read_model(&path))?
        })
        .collect();
    models.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    models
}

#[must_use]
pub fn selected(data_dir: &Path) -> Option<String> {
    fs::read_to_string(selection(data_dir)).ok()
}

pub(crate) fn select(data_dir: &Path, id: &str) -> Result<()> {
    write(&selection(data_dir), id.as_bytes())
}

pub(crate) fn registered(data_dir: &Path, id: &str) -> Result<LocalModel> {
    list(data_dir)
        .into_iter()
        .find(|model| model.id == id)
        .ok_or_else(|| error(format!("Unknown Images model '{id}'.")))
}

pub fn add(data_dir: &Path, folder: &Path) -> Result<LocalModel> {
    let folder = folder.canonicalize()?;
    let manifest = manifest(&folder)?;
    let hash = Sha256::digest(folder.as_os_str().as_encoded_bytes());
    let id = format!("local-image-{}", hex::encode(&hash[..12]));
    let name = manifest
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Local image model".into());
    let model = LocalModel { id, name, folder };
    model.bundle_from(manifest)?;
    let bytes = serde_json::to_vec(&model).map_err(|err| error(err.to_string()))?;
    write(
        &registry(data_dir).join(format!("{}.json", model.id)),
        &bytes,
    )?;
    Ok(model)
}

/// Register compatible models in a selected folder and its subfolders, without copying weights.
pub fn add_all(data_dir: &Path, folder: &Path) -> Result<Vec<LocalModel>> {
    let root = folder.canonicalize()?;
    let mut pending = vec![(root.clone(), 0usize)];
    let mut folders = Vec::new();
    while let Some((folder, depth)) = pending.pop() {
        if is_model_folder(&folder)? {
            folders.push(folder);
            continue;
        }
        if depth >= DISCOVERY_DEPTH {
            continue;
        }
        let mut children: Vec<PathBuf> = fs::read_dir(&folder)?
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                entry
                    .file_type()
                    .ok()
                    .filter(|kind| kind.is_dir())
                    .map(|_| entry.path())
            })
            .collect();
        children.sort();
        pending.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
    }
    if folders.is_empty() {
        return Err(error(format!(
            "No compatible picture models found under {}.",
            root.display()
        )));
    }
    let mut models = folders
        .iter()
        .map(|folder| add(data_dir, folder))
        .collect::<Result<Vec<_>>>()?;
    models.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(models)
}

fn is_model_folder(folder: &Path) -> Result<bool> {
    if folder.join(MANIFEST).is_file() {
        return Ok(true);
    }
    let names: Vec<_> = fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let count = |prefix: &str, extension: &str| {
        names
            .iter()
            .filter(|name| {
                let lower = name.to_ascii_lowercase();
                lower.starts_with(prefix) && lower.ends_with(extension)
            })
            .count()
    };
    Ok(count("flux-2-klein-4b-", ".gguf") == 1
        && count("qwen3-4b-", ".gguf") == 1
        && count("flux2-vae", ".safetensors") == 1)
}

impl LocalModel {
    pub(crate) fn bundle(&self) -> Result<ImageBundle> {
        self.bundle_from(manifest(&self.folder)?)
    }

    #[must_use]
    pub fn ready(&self) -> bool {
        self.bundle().is_ok()
    }

    /// Total size of the weight files used by this model, or zero while they are unavailable.
    #[must_use]
    pub fn size_bytes(&self) -> u64 {
        let Ok(bundle) = self.bundle() else {
            return 0;
        };
        [
            Some(bundle.diffusion_model),
            Some(bundle.vae),
            Some(bundle.llm),
            bundle.llm_vision,
        ]
        .into_iter()
        .flatten()
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|metadata| metadata.len())
        .sum()
    }

    fn bundle_from(&self, manifest: Manifest) -> Result<ImageBundle> {
        if manifest.steps == 0 || !manifest.cfg.is_finite() || manifest.cfg <= 0.0 {
            return Err(error("Image model steps and CFG must be positive."));
        }
        let file = |name: &str| model_file(&self.folder, name);
        Ok(ImageBundle {
            id: self.id.clone(),
            dir: self.folder.clone(),
            diffusion_model: file(&manifest.diffusion_model)?,
            vae: file(&manifest.vae)?,
            llm: file(&manifest.text_encoder)?,
            llm_vision: manifest.vision_encoder.as_deref().map(file).transpose()?,
            lora_dir: self.folder.clone(),
            lora_file: String::new(),
            generation: Generation {
                sampler: manifest.sampler,
                steps: manifest.steps,
                custom_sigmas: Vec::new(),
                txt_cfg: manifest.cfg,
                lora_file: String::new(),
                lora_multiplier: 1.0,
                negative_prompt: String::new(),
            },
        })
    }
}

fn model_file(folder: &Path, name: &str) -> Result<PathBuf> {
    let extension = Path::new(name).extension().and_then(|value| value.to_str());
    if !safe_relative(name) || !matches!(extension, Some("gguf" | "safetensors")) {
        return Err(error(format!(
            "Use a relative .gguf or .safetensors path for '{name}'."
        )));
    }
    let path = folder.join(name);
    if !path
        .metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        return Err(error(format!(
            "Image model file is missing or empty: {}",
            path.display()
        )));
    }
    Ok(path)
}

fn manifest(folder: &Path) -> Result<Manifest> {
    let path = folder.join(MANIFEST);
    match fs::read_to_string(&path) {
        Ok(contents) => {
            toml::from_str(&contents).map_err(|err| error(format!("{}: {err}", path.display())))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => flux_manifest(folder),
        Err(err) => Err(err.into()),
    }
}

fn flux_manifest(folder: &Path) -> Result<Manifest> {
    let names: Vec<_> = fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let find = |prefix: &str, extension: &str| {
        let mut matching = names.iter().filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower.starts_with(prefix) && lower.ends_with(extension)
        });
        let file = matching.next().cloned();
        if matching.next().is_some() {
            None
        } else {
            file
        }
    };
    let (Some(diffusion_model), Some(text_encoder), Some(vae)) = (
        find("flux-2-klein-4b-", ".gguf"),
        find("qwen3-4b-", ".gguf"),
        find("flux2-vae", ".safetensors"),
    ) else {
        return Err(error(format!(
            "Choose a FLUX.2 Klein 4B folder with one transformer, encoder and VAE, or add {MANIFEST} to describe your model files."
        )));
    };
    Ok(Manifest {
        name: None,
        diffusion_model,
        text_encoder,
        vae,
        vision_encoder: None,
        sampler: euler(),
        steps: four(),
        cfg: one(),
    })
}

pub(crate) fn validate_selection(data_dir: &Path, id: &str) -> Result<()> {
    if Catalog::by_id(id).is_none() {
        registered(data_dir, id)?.bundle()?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "own_models_tests.rs"]
mod tests;
