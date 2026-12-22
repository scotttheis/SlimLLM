//! The places registry: `<data>/model_places.toml`, which remembers models found outside
//! the models folder. Nothing is copied or moved; the registry only points at the files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Kind;

/// One remembered model location. For Chat `path` is the GGUF file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceEntry {
    pub id: String,
    pub kind: Kind,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found_in: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default, rename = "place")]
    places: Vec<PlaceEntry>,
}

/// The registry of found models.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    entries: Vec<PlaceEntry>,
}

impl Places {
    /// Where the registry lives inside the data folder.
    #[must_use]
    pub fn file(data_dir: &Path) -> PathBuf {
        data_dir.join("model_places.toml")
    }

    /// Loads the registry. A missing or unreadable file is an empty registry; entries whose
    /// path no longer exists are dropped.
    #[must_use]
    pub fn load(data_dir: &Path) -> Self {
        let parsed = fs::read_to_string(Self::file(data_dir))
            .ok()
            .and_then(|text| toml::from_str::<File>(&text).ok())
            .unwrap_or_default();
        let mut entries = parsed.places;
        entries.retain(|entry| entry.path.exists());
        Self { entries }
    }

    /// Saves the registry through a temporary file and rename.
    pub fn save(&self, data_dir: &Path) -> io::Result<()> {
        let path = Self::file(data_dir);
        fs::create_dir_all(data_dir)?;
        let text = toml::to_string(&File {
            places: self.entries.clone(),
        })
        .map_err(io::Error::other)?;
        let temporary =
            path.with_file_name(format!("model_places.toml.tmp-{}", std::process::id()));
        let result = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    /// Adds an entry, replacing one with the same id.
    pub fn set(&mut self, entry: PlaceEntry) {
        match self.entries.iter_mut().find(|e| e.id == entry.id) {
            Some(existing) => *existing = entry,
            None => self.entries.push(entry),
        }
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PlaceEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Every registered place, in registry order.
    #[must_use]
    pub fn entries(&self) -> &[PlaceEntry] {
        &self.entries
    }

    /// The registered Chat model files, in registry order.
    #[must_use]
    pub fn chat_files(&self) -> Vec<PathBuf> {
        self.entries
            .iter()
            .filter(|e| e.kind == Kind::Chat)
            .map(|e| e.path.clone())
            .collect()
    }
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
