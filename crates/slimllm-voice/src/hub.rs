//! The Voice models as entries of the combined model list (the hub in `slimllm-mcp`).

use std::path::{Path, PathBuf};

use slimllm_core::models::places::Places;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind, Place};

use crate::manifest::{Manifest, ModelSpec};

/// The models Voice cannot run without; they are the suggested ones.
const SUGGESTED: [&str; 3] = ["pocket-tts", "moonshine-base-en", "silero-vad"];

/// Every Voice model of `voice_models.toml` as a hub entry. Voice has no availability type of
/// its own: Ready means every file is there with its size.
#[must_use]
pub fn hub_entries(models_dir: &Path, data_dir: &Path, places: &Places) -> Vec<Entry> {
    let has_token = slimllm_core::hf::load(data_dir).is_some();
    Manifest::built_in()
        .map(|m| m.models)
        .unwrap_or_default()
        .iter()
        .map(|spec| entry(spec, models_dir, places, has_token))
        .collect()
}

fn folder_is_complete(spec: &ModelSpec, folder: &Path) -> bool {
    spec.files
        .iter()
        .all(|f| std::fs::metadata(folder.join(&f.path)).is_ok_and(|m| m.len() == f.bytes))
}

fn entry(spec: &ModelSpec, models_dir: &Path, places: &Places, has_token: bool) -> Entry {
    let registered = places
        .get(&spec.id)
        .filter(|p| p.kind == Kind::Voice && folder_is_complete(spec, &p.path));
    let normal: PathBuf = models_dir.join(&spec.dir);
    let (folder, found_in) = match registered {
        Some(p) => (p.path.clone(), p.found_in.clone()),
        None => (normal.clone(), None),
    };
    let mut entry = Entry {
        id: spec.id.clone(),
        kind: Kind::Voice,
        name: spec.name.clone(),
        about: spec.licence_note.clone(),
        files: spec
            .files
            .iter()
            .map(|f| FileSpec {
                path: format!("{}/{}", spec.dir, f.path),
                bytes: f.bytes,
                sha256: f.sha256.clone(),
                url: f.url.clone(),
            })
            .collect(),
        licence: spec.licence.clone(),
        gated: spec.gated,
        // Voice runs on CPU, so its three required parts use no graphics memory.
        min_vram_mib: SUGGESTED.contains(&spec.id.as_str()).then_some(0),
        suggested: SUGGESTED.contains(&spec.id.as_str()),
        place: None,
        engine_id: None,
        page: Some(spec.source.clone()),
        local_bytes: None,
        availability: Availability::Ready,
    };
    if !spec.files.is_empty() && folder_is_complete(spec, &folder) {
        entry.place = Some(Place {
            path: folder,
            found_in,
        });
    } else if spec.gated && !has_token {
        entry.availability = Availability::NeedsSignIn;
    } else {
        entry.availability = Availability::Download {
            bytes_left: entry.bytes_left(models_dir),
        };
    }
    entry
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod tests;
