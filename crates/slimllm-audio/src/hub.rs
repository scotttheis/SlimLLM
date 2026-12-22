//! The Audio models as entries of the combined model list (the hub in `slimllm-mcp`).

use std::path::Path;

use slimllm_core::models::places::Places;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind, Place};

use crate::install::Availability as Install;
use crate::manifest::{Manifest, ModelSpec};

/// Every built-in Audio model, then the user's own folders, as hub entries. Installed → Ready;
/// files here but a pickle left to convert → `Download` with 0 bytes left (Load only converts).
#[must_use]
pub fn hub_entries(models_dir: &Path, data_dir: &Path, places: &Places) -> Vec<Entry> {
    let has_token = crate::hf_token::load(data_dir).is_some();
    let mut rows: Vec<Entry> = Manifest::built_in()
        .map(|m| m.models)
        .unwrap_or_default()
        .iter()
        .map(|spec| catalog_entry(spec, models_dir, data_dir, places, has_token))
        .collect();
    for own in crate::own_models::list(data_dir) {
        let availability = match crate::own_models::check_folder(&own.dir) {
            Ok(_) => Availability::Ready,
            Err(error) => Availability::Unavailable(error.to_string()),
        };
        let place = matches!(availability, Availability::Ready).then(|| Place {
            path: own.dir.clone(),
            found_in: None,
        });
        rows.push(Entry {
            about: format!("Your own {} model in {}", own.engine, own.dir.display()),
            id: own.id,
            kind: Kind::Audio,
            name: own.name,
            files: Vec::new(),
            licence: "your own".into(),
            gated: false,
            min_vram_mib: None,
            suggested: false,
            place,
            engine_id: None,
            page: None,
            local_bytes: None,
            availability,
        });
    }
    rows
}

fn catalog_entry(
    spec: &ModelSpec,
    models_dir: &Path,
    data_dir: &Path,
    places: &Places,
    has_token: bool,
) -> Entry {
    let files = spec
        .files
        .iter()
        .map(|f| FileSpec {
            path: format!("{}/{}", spec.dir, f.path),
            bytes: f.bytes,
            sha256: f.sha256.clone(),
            url: crate::download::file_url(spec, f),
        })
        .collect();
    let mut entry = Entry {
        id: spec.id.clone(),
        kind: Kind::Audio,
        name: spec.name.clone(),
        about: spec.description.clone(),
        files,
        licence: spec.licence.clone(),
        gated: spec.gated,
        min_vram_mib: crate::manifest::approximate_vram_mib(&spec.engine),
        suggested: spec.default,
        place: None,
        engine_id: None,
        page: Some(spec.source.clone()),
        local_bytes: None,
        availability: Availability::Ready,
    };
    let state = crate::install::availability(spec, models_dir, data_dir, places, has_token);
    entry.availability = match state {
        Install::Installed | Install::NeedsConvert => {
            let path = crate::model_files::model_dir(spec, models_dir, places);
            let found_in = places
                .get(&spec.id)
                .filter(|p| p.path == path)
                .and_then(|p| p.found_in.clone());
            entry.place = Some(Place { path, found_in });
            if state == Install::NeedsConvert {
                Availability::Download { bytes_left: 0 }
            } else {
                Availability::Ready
            }
        }
        Install::Download => Availability::Download {
            bytes_left: entry.bytes_left(models_dir),
        },
        Install::NeedsSignIn => Availability::NeedsSignIn,
        Install::Unavailable(why) => Availability::Unavailable(why),
    };
    entry
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod tests;
