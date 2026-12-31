//! The character files the Assistant tab can show: `.vrm` files in `<data_dir>/avatars`. An
//! avatar's name is its file name without `.vrm`.

use std::path::{Path, PathBuf};

const FOLDER: &str = "avatars";
/// The names of the download's avatars that were already offered.
const OFFERED: &str = "packaged_avatars.json";

#[must_use]
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// The avatars in the folder, by name; a missing folder has none.
#[must_use]
pub fn list(data_dir: &Path) -> Vec<String> {
    let files = files(data_dir).into_iter();
    let mut names: Vec<String> = files.map(|(name, _)| name).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// The file of the avatar called `name`.
#[must_use]
pub fn file(data_dir: &Path, name: &str) -> Option<PathBuf> {
    let mut files = files(data_dir).into_iter();
    files.find(|(own, _)| own == name).map(|(_, path)| path)
}

/// Where the download keeps its avatars: inside the app on a Mac, beside the program elsewhere.
#[must_use]
pub fn packaged_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let folder = exe.parent()?;
    Some(if cfg!(target_os = "macos") {
        folder.parent()?.join("Resources").join(FOLDER)
    } else {
        folder.join(FOLDER)
    })
}

/// Copies each avatar of the download into the person's folder, with its personality
/// (`<name>.personality.txt` beside it), once: a deleted one stays away,
/// and one of the same name is never written over. Returns the first one copied for a person who
/// had no avatars at all.
pub fn add_packaged(data_dir: &Path, packaged: &Path) -> std::io::Result<Option<String>> {
    let new = vrm_files(packaged);
    if new.is_empty() {
        return Ok(None);
    }
    let list_file = data_dir.join(OFFERED);
    let mut offered: Vec<String> = match std::fs::read(&list_file) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let own = list(data_dir);
    let mut first = None;
    let before = offered.len();
    for (name, from) in new {
        if offered.contains(&name) {
            continue;
        }
        if !own.iter().any(|own| crate::closet::same(own, &name)) {
            let folder = folder(data_dir);
            std::fs::create_dir_all(&folder)?;
            // Renamed into place, so that half a file is never listed.
            let part = folder.join(format!("{name}.part"));
            std::fs::copy(&from, &part)?;
            std::fs::rename(&part, folder.join(format!("{name}.vrm")))?;
            if let Ok(words) = std::fs::read_to_string(from.with_extension("personality.txt"))
                && let Err(error) = crate::personalities::add_packaged(data_dir, &name, &words)
            {
                // The person's own could not be read: they are not touched.
                tracing::warn!("{name} comes without her personality: {error}");
            }
            first.get_or_insert_with(|| name.clone());
        }
        offered.push(name);
    }
    if offered.len() > before {
        std::fs::write(&list_file, serde_json::to_string(&offered)?)?;
    }
    Ok(first.filter(|_| own.is_empty()))
}

fn files(data_dir: &Path) -> Vec<(String, PathBuf)> {
    vrm_files(&folder(data_dir))
}

fn vrm_files(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_file())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("vrm"))
        })
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packaged_avatar_comes_once_and_never_over_an_own_one() {
        let (package, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (package, data) = (package.path(), data.path());
        assert_eq!(add_packaged(data, &package.join("none")).unwrap(), None);
        std::fs::write(package.join("Kiana.vrm"), "shipped").unwrap();
        std::fs::write(package.join("Kiana.personality.txt"), "You are Kiana.\n").unwrap();
        let new = add_packaged(data, package).unwrap();
        assert_eq!(new.as_deref(), Some("Kiana"));
        let kiana = file(data, "Kiana").unwrap();
        assert_eq!(std::fs::read_to_string(&kiana).unwrap(), "shipped");
        assert_eq!(std::fs::read_dir(folder(data)).unwrap().count(), 1);
        let told = crate::personalities::Personalities::load(data).unwrap();
        assert_eq!(told.of(Some("Kiana")).unwrap().words, "You are Kiana.");
        // Deleted, she stays away.
        std::fs::remove_file(&kiana).unwrap();
        assert_eq!(add_packaged(data, package).unwrap(), None);
        assert!(list(data).is_empty());

        // A person's own of that name is kept, also in other letters.
        let data = tempfile::tempdir().unwrap();
        let data = data.path();
        std::fs::create_dir_all(folder(data)).unwrap();
        std::fs::write(folder(data).join("kiana.vrm"), "own").unwrap();
        std::fs::write(package.join("Two.vrm"), "two").unwrap();
        // Someone with avatars gets the new one, but is not switched to it.
        assert_eq!(add_packaged(data, package).unwrap(), None);
        assert_eq!(list(data), ["kiana", "Two"]);
        let own = std::fs::read_to_string(folder(data).join("kiana.vrm")).unwrap();
        assert_eq!(own, "own");
        assert!(!crate::personalities::file(data).exists());
    }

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
        assert_eq!(file(dir.path(), "kyle"), Some(avatars.join("kyle.VRM")));
        assert_eq!(file(dir.path(), "../kyle"), None);
    }
}
