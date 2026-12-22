//! The model picker's data (task 9.18): every known speech model with its state, and the
//! install step behind a click: download (with the saved token only for gated models), then
//! convert any PyTorch pickles into safetensors, as Audio never loads pickles (§3.3).

use std::path::Path;

use serde::Serialize;
use slimllm_core::models::places::Places;

use crate::download::{self, Progress};
use crate::error::AudioError;
use crate::manifest::{Manifest, ModelSpec};
use crate::traits::Cancel;

/// What a picker row offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum Availability {
    /// Ready to load.
    Installed,
    /// Files are here but a pickle still needs converting (the install step does it).
    NeedsConvert,
    /// Not here yet; a click downloads it.
    Download,
    /// Gated on Hugging Face and no token is saved.
    NeedsSignIn,
    /// Cannot be offered (no file list, or this build has no engine for it).
    Unavailable(String),
}

/// One picker row.
#[derive(Clone, Debug, Serialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub speed_note: String,
    pub licence: String,
    pub size_bytes: u64,
    pub default: bool,
    pub gated: bool,
    /// Added by the user with "Add my own model".
    pub own: bool,
    pub availability: Availability,
}

/// Every model in the built-in list, then the user's own folders.
#[must_use]
pub fn catalog(models_dir: &Path, data_dir: &Path) -> Vec<CatalogEntry> {
    let has_token = crate::hf_token::load(data_dir).is_some();
    let places = Places::load(data_dir);
    let mut rows: Vec<CatalogEntry> = Manifest::built_in()
        .map(|m| m.models)
        .unwrap_or_default()
        .into_iter()
        .map(|spec| {
            let availability = availability(&spec, models_dir, data_dir, &places, has_token);
            CatalogEntry {
                id: spec.id,
                name: spec.name,
                description: spec.description,
                speed_note: spec.speed_note,
                licence: spec.licence,
                size_bytes: spec.size_bytes,
                default: spec.default,
                gated: spec.gated,
                own: false,
                availability,
            }
        })
        .collect();
    for own in crate::own_models::list(data_dir) {
        let availability = match crate::own_models::check_folder(&own.dir) {
            Ok(_) => Availability::Installed,
            Err(error) => Availability::Unavailable(error.to_string()),
        };
        let size_bytes = own.size_bytes();
        rows.push(CatalogEntry {
            id: own.id,
            name: own.name,
            description: format!("Your own {} model in {}", own.engine, own.dir.display()),
            speed_note: String::new(),
            licence: "your own".into(),
            size_bytes,
            default: false,
            gated: false,
            own: true,
            availability,
        });
    }
    rows
}

pub(crate) fn availability(
    spec: &ModelSpec,
    models_dir: &Path,
    data_dir: &Path,
    places: &Places,
    has_token: bool,
) -> Availability {
    if !crate::model_files::engine_supported(&spec.engine) {
        return Availability::Unavailable(format!("this build has no {} engine", spec.engine));
    }
    if spec.files.is_empty() {
        return Availability::Unavailable("no file list is known for it".into());
    }
    let folder = crate::model_files::model_dir(spec, models_dir, places);
    if spec.missing_files_in(&folder).is_empty() {
        return match crate::model_files::problem_with(spec, models_dir, data_dir, places) {
            None => Availability::Installed,
            Some(_) => Availability::NeedsConvert,
        };
    }
    if spec.gated && !has_token {
        Availability::NeedsSignIn
    } else {
        Availability::Download
    }
}

/// Downloads `id` into `models_dir` and converts its pickles. Returns at once with
/// [`AudioError::NeedsSignIn`] when a gated model has no saved token.
pub async fn install(
    id: &str,
    models_dir: &Path,
    data_dir: &Path,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<(), AudioError> {
    let manifest = Manifest::built_in()?;
    let spec = manifest
        .model(id)
        .cloned()
        .ok_or_else(|| AudioError::UnknownModel(id.into()))?;
    if !crate::model_files::engine_supported(&spec.engine) {
        return Err(AudioError::Download(format!(
            "this build has no {} engine",
            spec.engine
        )));
    }
    // A complete copy somewhere else on the PC is used where it is: nothing to download.
    let places = Places::load(data_dir);
    let folder = crate::model_files::model_dir(&spec, models_dir, &places);
    if folder != models_dir.join(&spec.dir) {
        return convert_pickles(&spec, &folder, data_dir).await;
    }
    let token = crate::hf_token::load(data_dir);
    if spec.gated && token.is_none() {
        return Err(AudioError::NeedsSignIn(spec.name.clone()));
    }
    let files = download::plan(&spec, models_dir)?;
    // The token goes only to the gated model's own downloads.
    let token = if spec.gated { token } else { None };
    download::download(&files, client, token.as_deref(), cancel, progress).await?;
    convert_pickles(&spec, &folder, data_dir).await
}

#[cfg(feature = "candle")]
async fn convert_pickles(
    spec: &ModelSpec,
    folder: &Path,
    data_dir: &Path,
) -> Result<(), AudioError> {
    if !spec.files.iter().any(|f| f.convert) {
        return Ok(());
    }
    let folder = folder.to_path_buf();
    let converted = crate::model_files::converted_dir(data_dir, &spec.id, &folder);
    tokio::task::spawn_blocking(move || crate::convert::convert_into(&folder, &converted))
        .await
        .map_err(|e| AudioError::Download(format!("conversion stopped: {e}")))??;
    Ok(())
}

#[cfg(not(feature = "candle"))]
async fn convert_pickles(
    spec: &ModelSpec,
    _folder: &Path,
    _data_dir: &Path,
) -> Result<(), AudioError> {
    if spec.files.iter().any(|f| f.convert) {
        return Err(AudioError::Download(
            "this build cannot convert PyTorch files; run `slimllm audio convert`".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
