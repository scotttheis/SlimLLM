//! Facts about model folders that need no speech engine: which engines this build runs, where a
//! converted copy of a pickle lives, and why a listed model is not ready. Shared by the engines,
//! the converter, the model picker and the desktop app (which is built without the engines).

use std::path::{Path, PathBuf};

use slimllm_core::models::Kind;
use slimllm_core::models::places::Places;

use crate::manifest::ModelSpec;

/// Converted copies of PyTorch pickles live under `<models_dir>/converted/`.
pub const CONVERTED_DIR: &str = "converted";

/// The engines SlimLLM runs, by the engine name in the model list.
#[must_use]
pub fn engine_supported(engine: &str) -> bool {
    matches!(
        engine,
        "kokoro" | "qwen3-tts" | "qwen3-tts-clone" | "vibevoice" | "indextts2"
    )
}

/// Where the converted `.safetensors` copy of a pickle goes.
#[must_use]
pub fn converted_path(models_dir: &Path, source: &Path) -> PathBuf {
    let base = models_dir.join(CONVERTED_DIR);
    let relative = source
        .strip_prefix(models_dir)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let folder = source.parent()?.file_name()?;
            Some(Path::new(folder).join(source.file_name()?))
        })
        .unwrap_or_else(|| source.file_name().map(PathBuf::from).unwrap_or_default());
    base.join(relative).with_extension("safetensors")
}

/// The folder of model `spec`: the registered place for its id when that one is complete,
/// else `<models_dir>/<dir>`.
#[must_use]
pub fn model_dir(spec: &ModelSpec, models_dir: &Path, places: &Places) -> PathBuf {
    match places.get(&spec.id) {
        Some(place)
            if place.kind == Kind::Audio
                && !spec.files.is_empty()
                && spec.missing_files_in(&place.path).is_empty() =>
        {
            place.path.clone()
        }
        _ => models_dir.join(&spec.dir),
    }
}

/// The folder that holds the converted copies of model `id` in `dir`. For a registered place
/// it is `<data>/audio/converted/<id>` (nothing is written into the found folder); otherwise
/// `<parent of dir>/converted/<folder name>`. A file inside is `<folder>/<path>.safetensors`.
#[must_use]
pub fn converted_dir(data_dir: &Path, id: &str, dir: &Path) -> PathBuf {
    converted_dir_with(data_dir, &Places::load(data_dir), id, dir)
}

/// The converted copy of `relative` (a pickle path inside the model folder).
#[must_use]
pub fn converted_file(converted: &Path, relative: &str) -> PathBuf {
    converted.join(relative).with_extension("safetensors")
}

/// Why a listed model is not ready: what is missing and what to do. `None` when it is.
/// Looks only at `<models_dir>/<dir>`; see [`problem_at`] for found copies.
#[must_use]
pub fn problem(spec: &ModelSpec, models_dir: &Path) -> Option<String> {
    problem_with(spec, models_dir, Path::new(""), &Places::default())
}

/// [`problem`], asking the places registry in `data_dir` first.
#[must_use]
pub fn problem_at(spec: &ModelSpec, models_dir: &Path, data_dir: &Path) -> Option<String> {
    problem_with(spec, models_dir, data_dir, &Places::load(data_dir))
}

/// [`problem_at`] with the registry already loaded.
#[must_use]
pub fn problem_with(
    spec: &ModelSpec,
    models_dir: &Path,
    data_dir: &Path,
    places: &Places,
) -> Option<String> {
    if spec.files.is_empty() {
        return Some("no files are known for it, so it cannot be downloaded".into());
    }
    let folder = model_dir(spec, models_dir, places);
    let missing = spec.missing_files_in(&folder);
    if !missing.is_empty() {
        return Some(format!("not installed (missing {})", missing.join(", ")));
    }
    let converted = converted_dir_with(data_dir, places, &spec.id, &folder);
    let done = spec
        .files
        .iter()
        .filter(|file| file.convert)
        .all(|file| converted_file(&converted, &file.path).is_file());
    if !done {
        return Some(format!(
            "not converted: run `slimllm audio convert \"{}\"`",
            folder.display()
        ));
    }
    None
}

/// [`converted_dir`] with the registry already loaded.
fn converted_dir_with(data_dir: &Path, places: &Places, id: &str, dir: &Path) -> PathBuf {
    if places.get(id).is_some_and(|place| place.path == dir) {
        return data_dir.join("audio").join(CONVERTED_DIR).join(id);
    }
    match (dir.parent(), dir.file_name()) {
        (Some(parent), Some(name)) => parent.join(CONVERTED_DIR).join(name),
        _ => dir.join(CONVERTED_DIR),
    }
}

#[cfg(test)]
#[path = "model_files_tests.rs"]
mod tests;
