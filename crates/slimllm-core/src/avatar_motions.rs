//! The motions kept for the Assistant tab's character: `.json` files a model wrote and
//! `.vrma` recordings, in `<data_dir>/avatar_motions`. Any avatar can play them.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

const FOLDER: &str = "avatar_motions";
const KINDS: [&str; 2] = ["json", "vrma"];
const MAX_NAME_CHARS: usize = 60;
/// Bigger files are refused.
pub const MAX_BYTES: u64 = 30 * 1024 * 1024;

#[must_use]
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// The kept motions, by name; a missing folder has none.
#[must_use]
pub fn list(data_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder(data_dir)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let kind = path.extension().and_then(|e| e.to_str());
            kind.is_some_and(|kind| KINDS.contains(&kind)) && path.is_file()
        })
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// A name that is safe as a file name; the way every motion is called.
pub fn good_name(name: &str) -> Result<String> {
    let name = name.trim();
    let fine = |c: char| c.is_alphanumeric() || " -_".contains(c);
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || !name.chars().all(fine) {
        return Err(Error::Message(format!(
            "a motion's name has 1 to {MAX_NAME_CHARS} letters, digits, spaces, - or _"
        )));
    }
    Ok(name.to_owned())
}

/// The file of the motion called `name`, if there is one.
#[must_use]
pub fn file(data_dir: &Path, name: &str) -> Option<PathBuf> {
    let name = good_name(name).ok()?;
    let files = KINDS.map(|kind| folder(data_dir).join(format!("{name}.{kind}")));
    files.into_iter().find(|file| file.is_file())
}

/// Keeps `bytes` as the motion called `name`. One of that name is replaced only with
/// `replace`.
pub fn save(data_dir: &Path, name: &str, kind: &str, bytes: &[u8], replace: bool) -> Result<()> {
    let name = good_name(name)?;
    let old = file(data_dir, &name);
    if old.is_some() && !replace {
        return Err(Error::Message(format!(
            "a motion named '{name}' is kept already; choose another name, or send replace"
        )));
    }
    let cannot = |error: std::io::Error| Error::Message(format!("cannot keep '{name}': {error}"));
    let folder = folder(data_dir);
    std::fs::create_dir_all(&folder).map_err(cannot)?;
    let new = folder.join(format!("{name}.{kind}"));
    let temporary = folder.join(format!("{name}.tmp"));
    std::fs::write(&temporary, bytes)
        .and_then(|()| std::fs::rename(&temporary, &new))
        .map_err(cannot)?;
    if let Some(old) = old.filter(|old| *old != new) {
        std::fs::remove_file(old).map_err(cannot)?;
    }
    Ok(())
}

/// Forgets the motion called `name`.
pub fn delete(data_dir: &Path, name: &str) -> Result<()> {
    let file = file(data_dir, name)
        .ok_or_else(|| Error::Message(format!("no kept motion is named '{name}'")))?;
    std::fs::remove_file(file)
        .map_err(|error| Error::Message(format!("cannot delete '{name}': {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motions_are_kept_replaced_and_deleted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert!(list(dir).is_empty());
        save(dir, " my wave ", "json", b"1", false).unwrap();
        assert_eq!(list(dir), ["my wave"]);
        assert!(save(dir, "my wave", "vrma", b"2", false).is_err());
        save(dir, "my wave", "vrma", b"2", true).unwrap();
        assert_eq!(list(dir), ["my wave"]);
        assert_eq!(std::fs::read(file(dir, "my wave").unwrap()).unwrap(), b"2");
        for bad in ["", "../x", "a/b", "c:\\d", "a.b"] {
            assert!(save(dir, bad, "json", b"", true).is_err(), "{bad}");
            assert!(file(dir, bad).is_none());
        }
        delete(dir, "my wave").unwrap();
        assert!(delete(dir, "my wave").is_err());
        assert!(list(dir).is_empty());
    }
}
