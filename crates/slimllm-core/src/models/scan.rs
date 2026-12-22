//! Finds catalog models and user-owned GGUF files in known model folders.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::download::Cancel;
use crate::engine::models::{gguf_stem, is_chat_model_file, split_part};
use crate::models::hash_cache::HashCache;
use crate::models::{Availability, Entry, Kind, Place};

const MAX_DEPTH: usize = 6;
const MAX_ENTRIES_PER_PLACE: usize = 200_000;
const MIN_GGUF_BYTES: u64 = 50 * 1024 * 1024;
const OWN_MODELS_PLACE: &str = "SlimLLM model folder";
const OWN_CHAT_MODELS_PLACE: &str = "SlimLLM chat model folder";

pub trait ScanEnvironment {
    fn get(&self, name: &str) -> Option<OsString>;
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessEnvironment;
impl ScanEnvironment for ProcessEnvironment {
    fn get(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
}
#[derive(Clone, Debug, Default)]
pub struct ScanPlaces {
    pub places: Vec<(PathBuf, String)>,
}
impl ScanPlaces {
    pub fn standard(config: &Config, env: &impl ScanEnvironment) -> Self {
        let mut places = Self::default();
        if let Ok(paths) = crate::paths::AppPaths::resolve(config) {
            for (path, label) in [
                (paths.models_dir().to_path_buf(), OWN_CHAT_MODELS_PLACE),
                (
                    config.audio.resolve_models_dir(paths.install_dir()),
                    OWN_MODELS_PLACE,
                ),
                (
                    config.voice.resolve_models_dir(paths.install_dir()),
                    OWN_MODELS_PLACE,
                ),
                (
                    config
                        .images
                        .models_dir(paths.models_dir(), paths.install_dir()),
                    OWN_MODELS_PLACE,
                ),
            ] {
                places.add(path, label);
            }
        }
        for folder in &config.models.extra_folders {
            places.add(folder.clone(), "Added folder");
        }
        if let Some(profile) = env.get("USERPROFILE").map(PathBuf::from) {
            for path in [
                profile.join(".lmstudio").join("models"),
                profile.join(".cache").join("lm-studio").join("models"),
            ] {
                places.add(path, "LM Studio");
            }
            let hf_home = env
                .get("HF_HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| profile.join(".cache").join("huggingface"));
            places.add(hf_home.join("hub"), "Hugging Face cache");
        } else if let Some(hf_home) = env.get("HF_HOME").filter(|value| !value.is_empty()) {
            places.add(PathBuf::from(hf_home).join("hub"), "Hugging Face cache");
        }
        places
    }
    fn add(&mut self, path: PathBuf, found_in: &str) {
        let key = path.to_string_lossy();
        if self
            .places
            .iter()
            .any(|(known, _)| known.to_string_lossy().eq_ignore_ascii_case(&key))
        {
            return;
        }
        self.places.push((path, found_in.to_owned()));
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanResult {
    pub matched: Vec<(String, Place)>,
    pub found_gguf: Vec<Entry>,
}
#[derive(Clone, Debug)]
struct ScannedFile {
    path: PathBuf,
    /// Filled in after the walk, for the files that are kept.
    canonical: PathBuf,
    size: u64,
    place_index: usize,
}
pub fn scan(
    places: &ScanPlaces,
    catalog: &[Entry],
    cache: &mut HashCache,
    cancel: &Cancel,
) -> ScanResult {
    let (mut own_roots, mut chat_roots) = (Vec::new(), Vec::new());
    for (path, found_in) in &places.places {
        if found_in == OWN_MODELS_PLACE || found_in == OWN_CHAT_MODELS_PLACE {
            let root = canonical_or_original(path);
            if found_in == OWN_CHAT_MODELS_PLACE {
                chat_roots.push(root.clone());
            }
            own_roots.push(root);
        }
    }
    let mut visited = HashSet::new();
    let mut files = Vec::new();
    for (place_index, (root, _)) in places.places.iter().enumerate() {
        if cancel.is_cancelled() {
            break;
        }
        let mut entries = 0;
        walk(
            root,
            0,
            place_index,
            &mut entries,
            &mut visited,
            &mut files,
            cancel,
        );
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let mut by_name_size: HashMap<(String, u64), Vec<(usize, usize)>> = HashMap::new();
    let mut seen_stems = HashSet::new();
    for (entry_index, entry) in catalog.iter().enumerate() {
        if let Some(stem) = &entry.engine_id {
            seen_stems.insert(stem.to_ascii_lowercase());
        }
        for (file_index, spec) in entry.files.iter().enumerate() {
            let Some(name) = Path::new(&spec.path).file_name() else {
                continue;
            };
            let name = name.to_string_lossy();
            by_name_size
                .entry((name.to_ascii_lowercase(), spec.bytes))
                .or_default()
                .push((entry_index, file_index));
            if let Some(stem) = gguf_stem(&name) {
                seen_stems.insert(stem.to_ascii_lowercase());
            }
        }
    }
    // Resolving a path opens the file, so only files that can matter are resolved.
    files.retain(|file| {
        let name = file.path.file_name().unwrap_or_default().to_string_lossy();
        by_name_size.contains_key(&(name.to_ascii_lowercase(), file.size))
            || (file.size >= MIN_GGUF_BYTES && gguf_stem(&name).is_some())
    });
    let mut unique_paths = HashSet::new();
    files.retain_mut(|file| {
        file.canonical = canonical_or_original(&file.path);
        unique_paths.insert(file.canonical.clone())
    });
    let mut result = ScanResult::default();
    let mut matched_keys = HashSet::new();
    let mut catalog_files = HashSet::new();
    for file in &files {
        if cancel.is_cancelled() || is_owned_path(&file.canonical, &own_roots) {
            continue;
        }
        let Some(name) = file.path.file_name() else {
            continue;
        };
        let key = (name.to_string_lossy().to_ascii_lowercase(), file.size);
        let Some(candidates) = by_name_size.get(&key) else {
            continue;
        };
        let Ok(actual_hash) = cache.hash_file(&file.path, cancel) else {
            continue;
        };
        for &(entry_index, file_index) in candidates {
            let entry = &catalog[entry_index];
            if !actual_hash.eq_ignore_ascii_case(&entry.files[file_index].sha256) {
                continue;
            }
            let Some(root) = model_root(&file.path, &entry.files[file_index].path) else {
                continue;
            };
            let place_root = canonical_or_original(&places.places[file.place_index].0);
            if !canonical_or_original(&root).starts_with(place_root) {
                continue;
            }
            let Some(model_files) = verify_entry(entry, &root, cache, cancel) else {
                continue;
            };
            let canonical_root = canonical_or_original(&root);
            if is_owned_path(&canonical_root, &own_roots) {
                continue;
            }
            let key = (entry.id.clone(), canonical_root.clone());
            if matched_keys.insert(key) {
                result.matched.push((
                    entry.id.clone(),
                    Place {
                        path: root,
                        found_in: Some(places.places[file.place_index].1.clone()),
                    },
                ));
                catalog_files.extend(model_files);
            }
        }
    }
    for file in files {
        if cancel.is_cancelled()
            || is_owned_path(&file.canonical, &chat_roots)
            || catalog_files.contains(&file.canonical)
            || file.size < MIN_GGUF_BYTES
        {
            continue;
        }
        let Some(name) = file.path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.to_ascii_lowercase().contains("mmproj") {
            continue;
        }
        let Some(stem) = gguf_stem(name) else {
            continue;
        };
        if split_part(stem).is_some_and(|(_, part)| part != "00001")
            || !is_chat_model_file(&file.path)
        {
            continue;
        }
        let stem = stem.to_owned();
        if !seen_stems.insert(stem.to_ascii_lowercase()) {
            continue;
        }
        result.found_gguf.push(Entry {
            id: format!("found:{stem}"),
            kind: Kind::Chat,
            name: stem.clone(),
            about: "Found on this PC".to_owned(),
            files: Vec::new(),
            licence: String::new(),
            gated: false,
            min_vram_mib: None,
            suggested: false,
            place: Some(Place {
                path: file.path,
                found_in: Some(places.places[file.place_index].1.clone()),
            }),
            engine_id: Some(stem),
            page: None,
            local_bytes: None,
            availability: Availability::Ready,
        });
    }
    result
}
fn verify_entry(
    entry: &Entry,
    root: &Path,
    cache: &mut HashCache,
    cancel: &Cancel,
) -> Option<Vec<PathBuf>> {
    let mut files = Vec::with_capacity(entry.files.len());
    for spec in &entry.files {
        if cancel.is_cancelled() {
            return None;
        }
        let path = root.join(&spec.path);
        let metadata = fs::metadata(&path).ok()?;
        if !metadata.is_file() || metadata.len() != spec.bytes {
            return None;
        }
        if !cache
            .hash_file(&path, cancel)
            .ok()?
            .eq_ignore_ascii_case(&spec.sha256)
        {
            return None;
        }
        files.push(canonical_or_original(&path));
    }
    Some(files)
}
fn model_root(file: &Path, relative_file: &str) -> Option<PathBuf> {
    let mut root = file.to_path_buf();
    let count = Path::new(relative_file).components().count();
    if count == 0 {
        return None;
    }
    for _ in 0..count {
        root = root.parent()?.to_path_buf();
    }
    let expected = root.join(relative_file).canonicalize().ok()?;
    (expected == file.canonicalize().ok()?).then_some(root)
}
fn walk(
    root: &Path,
    depth: usize,
    place_index: usize,
    entries: &mut usize,
    visited: &mut HashSet<PathBuf>,
    files: &mut Vec<ScannedFile>,
    cancel: &Cancel,
) {
    if cancel.is_cancelled() || depth > MAX_DEPTH || protected_path(root) {
        return;
    }
    let canonical = canonical_or_original(root);
    if !visited.insert(canonical) {
        return;
    }
    let Ok(read_dir) = fs::read_dir(root) else {
        return;
    };
    let mut children = Vec::new();
    for child in read_dir {
        if cancel.is_cancelled() || *entries >= MAX_ENTRIES_PER_PLACE {
            break;
        }
        *entries += 1;
        if let Ok(child) = child {
            children.push(child);
        }
    }
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        if cancel.is_cancelled() {
            break;
        }
        let path = child.path();
        let Ok(file_type) = child.file_type() else {
            continue;
        };
        let metadata = if file_type.is_symlink() {
            fs::metadata(&path)
        } else {
            child.metadata()
        };
        let Ok(metadata) = metadata else { continue };
        if metadata.is_dir() {
            if depth < MAX_DEPTH && !skipped_directory(&path, &metadata) {
                walk(
                    &path,
                    depth + 1,
                    place_index,
                    entries,
                    visited,
                    files,
                    cancel,
                );
            }
        } else if metadata.is_file() {
            files.push(ScannedFile {
                canonical: PathBuf::new(),
                path,
                size: metadata.len(),
                place_index,
            });
        }
    }
}
fn skipped_directory(path: &Path, metadata: &fs::Metadata) -> bool {
    if protected_path(path)
        || protected_path(&canonical_or_original(path))
        || is_hidden_or_system(metadata)
    {
        return true;
    }
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}
fn protected_path(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        name.eq_ignore_ascii_case("Windows")
            || name.eq_ignore_ascii_case("Program Files")
            || name.to_ascii_lowercase().starts_with("program files (")
    })
}
#[cfg(windows)]
fn is_hidden_or_system(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & (0x2 | 0x4) != 0
}
#[cfg(not(windows))]
fn is_hidden_or_system(_: &fs::Metadata) -> bool {
    false
}
fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}
fn is_owned_path(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}
#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
