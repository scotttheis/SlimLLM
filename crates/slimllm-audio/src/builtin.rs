//! Built-in voices as narrators, short model names and model renames.
//!
//! Every installed model's own voices (Kokoro's packs, Qwen CustomVoice's speakers) are saved
//! as ordinary narrators once, so they can be listed, tagged, coloured and renamed before any
//! model is loaded. A voice the user deletes is not added again (`builtin_seeded.json`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AudioError, Result};
use crate::manifest::Manifest;
use crate::narrators::{AccentTag, GenderTag, NarratorStore};
use crate::traits::{ModelEntry, VoiceRef};

/// The short name of a model id from the built-in list; unknown (own) models keep their id.
#[must_use]
pub fn short_name(model_id: &str) -> String {
    Manifest::built_in()
        .ok()
        .and_then(|manifest| {
            manifest.model(model_id).map(|spec| {
                if spec.short.is_empty() {
                    spec.name.clone()
                } else {
                    spec.short.clone()
                }
            })
        })
        .unwrap_or_else(|| model_id.to_owned())
}

/// The names the user gave models, kept in `<data>/audio/model_names.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModelNames {
    format_version: u32,
    names: BTreeMap<String, String>,
    #[serde(skip)]
    path: PathBuf,
}

impl ModelNames {
    /// Loads the file; a missing file means no renames.
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("audio").join("model_names.json");
        let mut names = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|error| AudioError::Manifest(format!("{}: {error}", path.display())))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error.into()),
        };
        names.format_version = 1;
        names.path = path;
        Ok(names)
    }

    /// What the pickers show: the user's name, else the short name.
    #[must_use]
    pub fn display(&self, model_id: &str) -> String {
        self.names
            .get(model_id)
            .cloned()
            .unwrap_or_else(|| short_name(model_id))
    }

    /// Renames a model; an empty name restores the short name. The id never changes.
    pub fn rename(&mut self, model_id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            self.names.remove(model_id);
        } else {
            self.names.insert(model_id.to_owned(), name.to_owned());
        }
        write_json(&self.path, self)
    }
}

/// One voice a model ships with, and what its name says about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinVoice {
    pub preset: String,
    pub accent: AccentTag,
    pub gender: GenderTag,
}

/// The voices a model of `engine` in `dir` offers, read from its files without loading it.
#[must_use]
pub fn builtin_voices(engine: &str, id: &str, dir: &Path, data_dir: &Path) -> Vec<BuiltinVoice> {
    match engine {
        "kokoro" => kokoro_names(&crate::model_files::converted_dir(data_dir, id, dir))
            .into_iter()
            .map(kokoro_voice)
            .collect(),
        "qwen3-tts" => qwen_speakers(dir)
            .into_iter()
            .map(|preset| BuiltinVoice {
                preset,
                accent: AccentTag::Other,
                gender: GenderTag::Other,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Converted Kokoro voice names: `<converted folder>/voices/*.safetensors`.
fn kokoro_names(converted: &Path) -> Vec<String> {
    let voices = converted.join("voices");
    let mut names: Vec<String> = std::fs::read_dir(voices)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "safetensors"))
        .filter_map(|path| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .collect();
    names.sort();
    names
}

/// Kokoro names start with accent and gender letters: `af_` American woman, `bm_` British man.
fn kokoro_voice(preset: String) -> BuiltinVoice {
    let mut letters = preset.chars();
    let accent = match letters.next() {
        Some('a') => AccentTag::Us,
        Some('b') => AccentTag::Uk,
        _ => AccentTag::Other,
    };
    let gender = match letters.next() {
        Some('m') => GenderTag::Male,
        Some('f') => GenderTag::Female,
        _ => GenderTag::Other,
    };
    BuiltinVoice {
        preset,
        accent,
        gender,
    }
}

fn qwen_speakers(dir: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(dir.join("config.json")) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let mut names: Vec<String> = json["talker_config"]["spk_id"]
        .as_object()
        .map(|speakers| speakers.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// `af_heart` -> `Heart`, `uncle_fu` -> `Uncle Fu`.
fn pretty(preset: &str, engine: &str) -> String {
    let words = if engine == "kokoro" {
        preset.split_once('_').map_or(preset, |(_, rest)| rest)
    } else {
        preset
    };
    words
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default, Serialize, Deserialize)]
struct Seeded {
    format_version: u32,
    done: Vec<String>,
}

/// Saves each installed model's built-in voices as narrators, once. Returns how many were added.
pub fn seed_builtin_narrators(
    data_dir: &Path,
    store: &mut NarratorStore,
    models: &[ModelEntry],
) -> Result<usize> {
    let path = data_dir.join("audio").join("builtin_seeded.json");
    let mut seeded: Seeded = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    seeded.format_version = 1;
    let mut added = 0;
    for model in models {
        for voice in builtin_voices(&model.engine, &model.id, &model.dir, data_dir) {
            let key = format!("{}:{}", model.engine, voice.preset);
            if seeded.done.contains(&key) {
                continue;
            }
            seeded.done.push(key);
            let wanted = VoiceRef::Preset(voice.preset.clone());
            if store
                .narrators()
                .iter()
                .any(|n| n.engine == model.engine && n.voice == wanted)
            {
                continue;
            }
            let label = engine_label(&model.engine);
            let base = format!("{label} {}", pretty(&voice.preset, &model.engine));
            let name = unique_name(store, &base);
            store.add_from_preset(&name, &model.engine, &voice.preset)?;
            store.set_tags(&name, voice.accent, voice.gender)?;
            added += 1;
        }
    }
    write_json(&path, &seeded)?;
    Ok(added)
}

/// Register the packaged Qwen Base reference clips once. Keep the working copies in user
/// data so a saved book can still use its narrator after replacing the app. A clip the person
/// already added from the package by hand is not added again.
pub fn seed_packaged_narrators(
    data_dir: &Path,
    clips: &Path,
    store: &mut NarratorStore,
) -> Result<()> {
    const ENGINE: &str = "qwen3-tts-clone";
    let audio = data_dir.join("audio");
    let marker = audio.join("packaged_narrators_v1.json");
    if marker.is_file() || !clips.is_dir() {
        return Ok(());
    }

    let destination = audio.join("packaged-narrators");
    std::fs::create_dir_all(&destination)?;
    let mut paths = std::fs::read_dir(clips)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    for source in paths {
        let Some(name) = source.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        if source.extension().is_none_or(|ext| ext != "wav") {
            continue;
        }
        let wav = destination.join(format!("{name}.wav"));
        let transcript = destination.join(format!("{name}.reference.txt"));
        if !wav.is_file() {
            std::fs::copy(&source, &wav)?;
        }
        if !transcript.is_file() {
            std::fs::copy(source.with_extension("reference.txt"), transcript)?;
        }
        if store.narrators().iter().any(|narrator| {
            narrator.engine == ENGINE
                && matches!(&narrator.voice, VoiceRef::Clip { wav: path, .. }
                    if *path == wav || *path == source)
        }) {
            continue;
        }
        store.add_from_clip(&unique_name(store, name), ENGINE, &wav)?;
    }
    write_json(&marker, &1)
}

fn engine_label(engine: &str) -> &'static str {
    match engine {
        "kokoro" => "Kokoro",
        "qwen3-tts" => "Qwen",
        _ => "Voice",
    }
}

fn unique_name(store: &NarratorStore, base: &str) -> String {
    let taken = |name: &str| {
        store
            .narrators()
            .iter()
            .any(|n| n.name.eq_ignore_ascii_case(name))
    };
    let mut name = base.to_owned();
    let mut counter = 2;
    while taken(&name) {
        name = format!("{base} {counter}");
        counter += 1;
    }
    name
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| AudioError::Manifest(error.to_string()))?;
    let staged = path.with_extension("json.tmp");
    std::fs::write(&staged, bytes)?;
    std::fs::rename(&staged, path)?;
    Ok(())
}

#[cfg(test)]
#[path = "builtin_tests.rs"]
mod tests;
