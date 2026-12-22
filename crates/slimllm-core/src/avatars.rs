//! The character files the Assistant tab can show: `.vrm` files in `<data_dir>/avatars`. An
//! avatar's name is its file name without `.vrm`.

use std::path::{Path, PathBuf};

const FOLDER: &str = "avatars";

#[must_use]
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// The avatars in the folder, by name; a missing folder has none.
#[must_use]
pub fn list(data_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder(data_dir)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_file())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("vrm"))
        })
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_vrm_files_are_listed_by_name() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list(dir.path()).is_empty());
        let avatars = folder(dir.path());
        std::fs::create_dir_all(avatars.join("folder.vrm")).unwrap();
        for file in ["Seed-san.vrm", "kyle.VRM", "notes.txt"] {
            std::fs::write(avatars.join(file), "").unwrap();
        }
        assert_eq!(list(dir.path()), ["kyle", "Seed-san"]);
    }
}
