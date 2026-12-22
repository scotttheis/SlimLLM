//! The `zip` advisories that deny.toml and .cargo/audit.toml ignore are all about
//! `ZipArchive::extract` (the project plan Section 8, 2026-11-13, "any-tts dependency gate").
//! That is safe only while none of our own code calls it, so this test fails if one does.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn our_own_code_never_calls_extract() {
    // Built from pieces so this file does not contain the text it looks for.
    let needle = format!(".{}(", "extract");
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in fs::read_dir(&crates).unwrap().flatten() {
        // Skip build output and vendored sources; only our own crates count.
        rust_files(&entry.path().join("src"), &mut files);
        rust_files(&entry.path().join("tests"), &mut files);
    }
    assert!(
        files.len() > 20,
        "found only {} source files; wrong folder?",
        files.len()
    );
    let offenders: Vec<_> = files
        .iter()
        .filter(|file| fs::read_to_string(file).is_ok_and(|text| text.contains(&needle)))
        .collect();
    assert!(
        offenders.is_empty(),
        "these files call an extract function; see deny.toml for why that is not allowed: {offenders:?}"
    );
}
