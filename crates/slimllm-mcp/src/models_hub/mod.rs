//! The combined model list: every Chat, Audio and Voice model with where it is, whether it can
//! be used now, and what is suggested for this graphics card. The GUI, the CLI and MCP all
//! read it from here. `get` downloads a model; nothing here restarts the engine.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use slimllm_core::config::Config;
use slimllm_core::download::Cancel;
use slimllm_core::engine::models::{chat_models, find_model_file_where};
use slimllm_core::models::hash_cache::HashCache;
use slimllm_core::models::places::{PlaceEntry, Places};
use slimllm_core::models::scan::{ProcessEnvironment, ScanPlaces, scan};
use slimllm_core::models::suggest::suggest;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind, Place};
use slimllm_core::paths::AppPaths;
use slimllm_core::setup::{StarterModel, parts};

mod get;
mod get_error;
mod jobs;
pub use get_error::GetError;

/// One rescan at a time in this program: each reads, adds to and saves the same files.
static SCANNING: Mutex<()> = Mutex::new(());

/// What a rescan found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanCounts {
    /// Catalog models (starters, Audio, Voice) found in another folder.
    pub matched: usize,
    /// Chat model files that are in no catalog.
    pub found_chat: usize,
}

/// The model list and the graphics-memory reading used to suggest its entries.
#[derive(Clone, Debug, Serialize)]
pub struct ModelList {
    pub gpu_vram_mib: Option<u64>,
    pub models: Vec<Entry>,
}

/// The model list for one configuration.
pub struct Hub {
    config: Config,
    paths: AppPaths,
    config_path: Option<PathBuf>,
    extra_folders: Mutex<Vec<PathBuf>>,
    vram_mib: OnceLock<Option<u64>>,
    jobs: jobs::Jobs,
}

impl Hub {
    #[must_use]
    pub fn new(config: Config, paths: AppPaths, config_path: Option<PathBuf>) -> Self {
        let extra = config.models.extra_folders.clone();
        Self {
            config,
            paths,
            config_path,
            extra_folders: Mutex::new(extra),
            vram_mib: OnceLock::new(),
            jobs: jobs::Jobs::default(),
        }
    }

    /// Every entry of `kind` (all kinds when `None`): Ready first, then suggested, then the
    /// rest; each group by name.
    #[must_use]
    pub fn list(&self, kind: Option<Kind>) -> Vec<Entry> {
        self.list_report(kind).models
    }

    /// The entries and the same cached graphics-memory reading used to mark them suggested.
    #[must_use]
    pub fn list_report(&self, kind: Option<Kind>) -> ModelList {
        self.list_report_with(kind, &parts().models, self.gpu_vram_mib())
    }

    /// The same cached graphics-memory reading used to mark suggested models.
    #[must_use]
    pub fn gpu_vram_mib(&self) -> Option<u64> {
        *self
            .vram_mib
            .get_or_init(slimllm_core::setup::gpu_total_mib)
    }

    fn list_with(
        &self,
        kind: Option<Kind>,
        starters: &[StarterModel],
        vram: Option<u64>,
    ) -> Vec<Entry> {
        self.list_report_with(kind, starters, vram).models
    }

    fn list_report_with(
        &self,
        kind: Option<Kind>,
        starters: &[StarterModel],
        vram_mib: Option<u64>,
    ) -> ModelList {
        let wants = |k: Kind| kind.is_none_or(|wanted| wanted == k);
        let places = Places::load(self.paths.data_dir());
        let mut entries = Vec::new();
        if wants(Kind::Chat) {
            entries.extend(chat_entries(starters, &self.paths, &places));
        }
        entries.extend(self.audio_entries(wants(Kind::Audio), &places));
        entries.extend(self.voice_entries(wants(Kind::Voice), &places));
        entries.extend(self.image_entries(wants(Kind::Image), &places));
        suggest(&mut entries, vram_mib);
        // Chat has named picks for each memory size; they replace the size-only rule.
        if let Some(pick) = slimllm_core::setup::parts().pick(vram_mib) {
            let ids = pick.ids();
            if entries.iter().any(|e| ids.contains(&e.id.as_str())) {
                for e in entries.iter_mut().filter(|e| e.kind == Kind::Chat) {
                    e.suggested = ids.contains(&e.id.as_str());
                }
            }
        }
        entries.sort_by_cached_key(|e| {
            let rank = match (&e.availability, e.suggested) {
                (Availability::Ready, _) => 0,
                (_, true) => 1,
                _ => 2,
            };
            (rank, e.name.to_lowercase())
        });
        ModelList {
            gpu_vram_mib: vram_mib,
            models: entries,
        }
    }

    #[cfg(feature = "audio")]
    fn audio_entries(&self, wanted: bool, places: &Places) -> Vec<Entry> {
        if !wanted {
            return Vec::new();
        }
        let data = self.paths.data_dir();
        let models = self
            .config
            .audio
            .resolve_models_dir(self.paths.install_dir());
        slimllm_audio::hub::hub_entries(&models, data, places)
    }

    #[cfg(not(feature = "audio"))]
    #[allow(clippy::unused_self)]
    fn audio_entries(&self, _wanted: bool, _places: &Places) -> Vec<Entry> {
        Vec::new()
    }

    #[cfg(feature = "voice")]
    fn voice_entries(&self, wanted: bool, places: &Places) -> Vec<Entry> {
        if !wanted {
            return Vec::new();
        }
        let data = self.paths.data_dir();
        let models = self
            .config
            .voice
            .resolve_models_dir(self.paths.install_dir());
        slimllm_voice::hub::hub_entries(&models, data, places)
    }

    #[cfg(not(feature = "voice"))]
    #[allow(clippy::unused_self)]
    fn voice_entries(&self, _wanted: bool, _places: &Places) -> Vec<Entry> {
        Vec::new()
    }

    fn image_entries(&self, wanted: bool, places: &Places) -> Vec<Entry> {
        if !wanted {
            return Vec::new();
        }
        let images = self.models_folder(Kind::Image);
        slimllm_image::hub::hub_entries(self.paths.models_dir(), &images, places)
    }

    /// Looks for models in the usual places again. A given folder is added to the saved
    /// configuration and to this hub's own list first. Found copies go into the places registry;
    /// hashes are remembered. Blocking: the caller runs it off the interface thread.
    pub fn rescan(&self, extra_folder: Option<PathBuf>) -> slimllm_core::Result<ScanCounts> {
        self.rescan_until(extra_folder, &Cancel::new())
    }

    /// [`Self::rescan`], stopped early by `cancel` (a program that is closing).
    pub fn rescan_until(
        &self,
        extra_folder: Option<PathBuf>,
        cancel: &Cancel,
    ) -> slimllm_core::Result<ScanCounts> {
        self.rescan_with(extra_folder, &parts().models, cancel)
    }

    fn rescan_with(
        &self,
        extra_folder: Option<PathBuf>,
        starters: &[StarterModel],
        cancel: &Cancel,
    ) -> slimllm_core::Result<ScanCounts> {
        let _scanning = SCANNING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(folder) = extra_folder {
            // Remembered for later runs, which may start in another folder.
            let folder = std::path::absolute(&folder).unwrap_or(folder);
            if let Some(path) = &self.config_path {
                slimllm_core::models_config::add_extra_folder(path, &folder)?;
            }
            let mut extra = self
                .extra_folders
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !extra.contains(&folder) {
                extra.push(folder);
            }
        }
        let mut config = self.config.clone();
        config.models.extra_folders = self
            .extra_folders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let data = self.paths.data_dir();
        let empty = Places::default();
        let mut catalog = chat_entries(starters, &self.paths, &empty);
        catalog.extend(self.audio_entries(true, &empty));
        catalog.extend(self.voice_entries(true, &empty));
        catalog.extend(self.image_entries(true, &empty));
        catalog.retain(|e| !e.files.is_empty());

        let cache_file = data.join("model_hashes.tsv");
        let mut cache = HashCache::load(&cache_file).unwrap_or_default();
        let found = scan(
            &ScanPlaces::standard(&config, &ProcessEnvironment),
            &catalog,
            &mut cache,
            cancel,
        );
        // A full disk or a read-only data folder only costs a re-hash next time.
        let _ = cache.save(&cache_file);

        let mut places = Places::load(data);
        for (id, place) in &found.matched {
            let Some(entry) = catalog.iter().find(|e| &e.id == id) else {
                continue;
            };
            let path = match (entry.kind, entry.files.first()) {
                (Kind::Chat, Some(file)) => place.path.join(&file.path),
                _ => place.path.clone(),
            };
            places.set(PlaceEntry {
                id: id.clone(),
                kind: entry.kind,
                path,
                found_in: place.found_in.clone(),
            });
        }
        for entry in &found.found_gguf {
            let Some(place) = &entry.place else { continue };
            places.set(PlaceEntry {
                id: entry.id.clone(),
                kind: Kind::Chat,
                path: place.path.clone(),
                found_in: place.found_in.clone(),
            });
        }
        places.save(data)?;
        Ok(ScanCounts {
            matched: found.matched.len(),
            found_chat: found.found_gguf.len(),
        })
    }
}

fn file_stem(name: &str) -> &str {
    name.strip_suffix(".gguf")
        .or_else(|| name.strip_suffix(".GGUF"))
        .unwrap_or(name)
}

/// The Chat entries: the starters, the other models of the models folder, found GGUF files.
fn chat_entries(starters: &[StarterModel], paths: &AppPaths, places: &Places) -> Vec<Entry> {
    let models_dir = paths.models_dir();
    let mut entries: Vec<Entry> = starters
        .iter()
        .map(|s| starter_entry(s, models_dir, places))
        .collect();
    let mut taken: HashSet<String> = entries
        .iter()
        .filter_map(|e| e.engine_id.as_ref().map(|id| id.to_lowercase()))
        .collect();
    let found: Vec<&PlaceEntry> = places
        .entries()
        .iter()
        .filter(|p| p.kind == Kind::Chat && p.id.starts_with("found:"))
        .filter(|p| !p.path.starts_with(models_dir))
        .collect();
    for model in chat_models(paths) {
        if !taken.insert(model.id.to_lowercase()) {
            continue;
        }
        let registered = found.iter().find(|p| {
            p.path.file_name().and_then(|n| n.to_str()).map(file_stem) == Some(model.id.as_str())
        });
        let (id, about, place) = match registered {
            Some(p) => (
                p.id.clone(),
                "Found on this PC",
                Some(Place {
                    path: p.path.clone(),
                    found_in: p.found_in.clone(),
                }),
            ),
            None => {
                let file = models_dir.join(format!("{}.gguf", model.id));
                (
                    model.id.clone(),
                    "In your models folder",
                    file.is_file().then_some(Place {
                        path: file,
                        found_in: None,
                    }),
                )
            }
        };
        entries.push(Entry {
            id,
            kind: Kind::Chat,
            name: model.id.clone(),
            about: about.to_owned(),
            files: Vec::new(),
            licence: String::new(),
            gated: false,
            min_vram_mib: None,
            suggested: false,
            place,
            engine_id: Some(model.id),
            page: None,
            local_bytes: model.size_bytes,
            availability: Availability::Ready,
        });
    }
    entries
}

/// A model with a picture file has its own folder, and the engine names it after that.
fn starter_engine_id(starter: &StarterModel) -> String {
    match (&starter.mmproj, starter.file.split_once('/')) {
        (Some(_), Some((folder, _))) => folder.to_owned(),
        _ => file_stem(starter.file.rsplit('/').next().unwrap_or(&starter.file)).to_owned(),
    }
}

/// The direct subfolder called `name`, ignoring case, with the spelling it has on disk.
fn folder_on_disk(models_dir: &Path, name: &str) -> Option<String> {
    std::fs::read_dir(models_dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|folder| folder.eq_ignore_ascii_case(name))
}

fn starter_entry(starter: &StarterModel, models_dir: &Path, places: &Places) -> Entry {
    let mut entry = Entry {
        id: starter.id.clone(),
        kind: Kind::Chat,
        name: starter.name.clone(),
        about: starter.about.clone(),
        files: std::iter::once(FileSpec {
            path: starter.file.clone(),
            bytes: starter.bytes,
            sha256: starter.sha256.clone(),
            url: starter.url.clone(),
        })
        .chain(starter.mmproj.iter().map(|m| FileSpec {
            path: m.file.clone(),
            bytes: m.bytes,
            sha256: m.sha256.clone(),
            url: m.url.clone(),
        }))
        .collect(),
        licence: starter.licence.clone(),
        gated: false,
        min_vram_mib: Some(starter.min_vram_mib),
        suggested: false,
        place: None,
        engine_id: Some(starter_engine_id(starter)),
        page: None,
        local_bytes: None,
        availability: Availability::Ready,
    };
    let name = starter.file.rsplit('/').next().unwrap_or(&starter.file);
    let sized = |path: &std::path::Path, bytes: u64| {
        std::fs::metadata(path).is_ok_and(|m| m.len() == bytes)
    };
    let here = find_model_file_where(models_dir, name, |path| {
        sized(path, starter.bytes)
            && starter.mmproj.as_ref().is_none_or(|extra| {
                let extra_name = extra.file.rsplit('/').next().unwrap_or(&extra.file);
                sized(&path.with_file_name(extra_name), extra.bytes)
            })
    });
    // With a picture file the engine names the model after its folder, spelled as on disk.
    let folder = starter
        .mmproj
        .as_ref()
        .and_then(|_| folder_on_disk(models_dir, &starter_engine_id(starter)));
    if let Some(folder) = &folder {
        entry.engine_id = Some(folder.clone());
    }
    if let Some((engine_id, path)) = here {
        let engine_id = folder
            .filter(|f| path.parent() == Some(models_dir.join(f).as_path()))
            .unwrap_or(engine_id);
        entry.engine_id = Some(engine_id);
        entry.place = Some(Place {
            path,
            found_in: None,
        });
    } else if let Some(p) = places.get(&starter.id).filter(|p| p.kind == Kind::Chat) {
        entry.place = Some(Place {
            path: p.path.clone(),
            found_in: p.found_in.clone(),
        });
    } else {
        entry.availability = Availability::Download {
            bytes_left: entry.bytes_left(models_dir),
        };
    }
    entry
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
