//! Types shared by every model list (Chat, Audio, Voice, later Image).

pub mod hash_cache;
pub mod places;
pub mod scan;
pub mod space;
pub mod suggest;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::download::part_path;

/// What a model is for. `Image` is used from Phase 19.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Chat,
    Audio,
    Voice,
    Image,
}

/// One file of a model, `path` relative to the models folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileSpec {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub url: String,
}

/// Where a model that is ready lives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub path: PathBuf,
    /// "LM Studio", "Hugging Face cache", ... for a copy found elsewhere.
    pub found_in: Option<String>,
}

/// What the user can do with a model right now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Ready,
    Download { bytes_left: u64 },
    NeedsSignIn,
    NeedsTerms { page: String },
    Downloading { done: u64, total: u64 },
    Unavailable(String),
}

/// One model in a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub about: String,
    /// Empty for a found non-catalog GGUF.
    pub files: Vec<FileSpec>,
    pub licence: String,
    pub gated: bool,
    pub min_vram_mib: Option<u64>,
    /// Set by `suggest()` (Chat) or by the catalog (Audio, Voice).
    pub suggested: bool,
    pub place: Option<Place>,
    /// Chat only: the id the router knows (`load_model`, `settings.model`).
    pub engine_id: Option<String>,
    /// The model's web page (terms link).
    pub page: Option<String>,
    pub availability: Availability,
    /// Size on disk of a model that has no catalog `files`.
    pub local_bytes: Option<u64>,
}

impl Entry {
    /// Total size of all files; for a model already on disk without any, its size there.
    #[must_use]
    pub fn bytes_total(&self) -> u64 {
        if self.files.is_empty() {
            return self.local_bytes.unwrap_or(0);
        }
        self.files.iter().map(|f| f.bytes).sum()
    }

    /// Bytes still to fetch: the size of each missing file, less what a `.part` file already
    /// holds. A file of the right size counts as done.
    #[must_use]
    pub fn bytes_left(&self, models_dir: &Path) -> u64 {
        self.files
            .iter()
            .map(|f| {
                let dest = models_dir.join(&f.path);
                if std::fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() == f.bytes) {
                    return 0;
                }
                let done = std::fs::metadata(part_path(&dest)).map_or(0, |m| m.len());
                f.bytes.saturating_sub(done)
            })
            .sum()
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
