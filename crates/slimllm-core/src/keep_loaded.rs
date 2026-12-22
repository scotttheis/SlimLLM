//! How long each desktop tab keeps its model loaded after the last use, in minutes. 0 (the
//! default) means until the person unloads it. Kept in `keep_loaded.json` in the data folder,
//! shared by the window and the MCP tool `keep_loaded`.

use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE: &str = "keep_loaded.json";

/// The longest wait that can be set: a week.
pub const MAX_MINUTES: u32 = 7 * 24 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeepLoaded {
    pub chat: u32,
    pub images: u32,
    pub audio: u32,
}

impl KeepLoaded {
    /// The saved values. A missing or broken file means never unload.
    #[must_use]
    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(data_dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(self, data_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(data_dir.join(FILE), serde_json::to_string_pretty(&self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_means_never_and_a_saved_value_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(KeepLoaded::load(dir.path()), KeepLoaded::default());
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(KeepLoaded::load(dir.path()), KeepLoaded::default());
        let set = KeepLoaded {
            images: 15,
            ..KeepLoaded::default()
        };
        set.save(dir.path()).unwrap();
        assert_eq!(KeepLoaded::load(dir.path()), set);
    }
}
