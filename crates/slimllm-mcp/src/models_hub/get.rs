//! Getting a model: the download job behind Load (design §5). One job at a time; a second
//! request waits behind it and shows as `Downloading` with 0 done. The hub never restarts the
//! engine: `get` says whether the caller must refresh it (Chat only).

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use slimllm_core::download::{self, DownloadFile, stays_inside};
use slimllm_core::download::{Cancel, DownloadError, Progress};
use slimllm_core::models::{Availability, Entry, Kind, space};
use slimllm_core::setup::{StarterModel, download_client, download_model};

use super::{GetError, Hub};

/// How often a waiting job checks for Cancel.
const CANCEL_POLL: Duration = Duration::from_millis(200);

impl Hub {
    /// Test hook: shows `id` as downloading without fetching anything.
    #[cfg(test)]
    pub(crate) fn mark_downloading(&self, id: &str) {
        self.jobs
            .set(id, Availability::Downloading { done: 0, total: 0 });
    }
}

impl Hub {
    /// `Downloading` while `id` is being fetched or waits for its turn; `None` otherwise.
    #[must_use]
    pub fn status(&self, id: &str) -> Option<Availability> {
        self.jobs
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    /// Stops the job for `id` (running or waiting). The partial file is kept. False when there
    /// is no such job.
    pub fn cancel(&self, id: &str) -> bool {
        self.jobs.cancel(id)
    }

    /// Makes `id` usable: downloads what is missing (and converts it, for Audio). Returns
    /// whether the engine must be refreshed before the model can be loaded (Chat). Ready
    /// models return at once. `progress` is called often.
    pub async fn get(
        &self,
        id: &str,
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<bool, GetError> {
        let client = download_client().map_err(|e| GetError::Failed(e.to_string()))?;
        self.get_with(id, &slimllm_core::setup::parts().models, &client, progress)
            .await
    }

    pub(super) async fn get_with(
        &self,
        id: &str,
        starters: &[StarterModel],
        client: &reqwest::Client,
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<bool, GetError> {
        let job = self.jobs.start(id);
        let turn = self.jobs.queue.lock();
        tokio::pin!(turn);
        // Waits in short slices so that Stop also works on a job whose turn has not come.
        let _turn = loop {
            if job.cancel.is_cancelled() {
                return Err(GetError::Cancelled);
            }
            if let Ok(turn) = tokio::time::timeout(CANCEL_POLL, &mut turn).await {
                break turn;
            }
        };
        self.run(id, starters, client, &job.cancel, progress).await
    }

    async fn run(
        &self,
        id: &str,
        starters: &[StarterModel],
        client: &reqwest::Client,
        cancel: &Cancel,
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<bool, GetError> {
        if cancel.is_cancelled() {
            return Err(GetError::Cancelled);
        }
        // Looked up after the wait: an earlier job may have fetched it already.
        let entry = self
            .list_with(None, starters, None)
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| GetError::Failed(format!("There is no model called '{id}'.")))?;
        let page = entry.page.clone().unwrap_or_default();
        let bytes_left = match &entry.availability {
            Availability::Ready => return Ok(false),
            Availability::Unavailable(why) => return Err(GetError::Failed(why.clone())),
            Availability::NeedsSignIn => return Err(GetError::NeedsSignIn(entry.name.clone())),
            Availability::Download { bytes_left } => *bytes_left,
            Availability::NeedsTerms { .. } | Availability::Downloading { .. } => 0,
        };
        let token = slimllm_core::hf::load(self.paths.data_dir());
        if entry.gated && token.is_none() {
            return Err(GetError::NeedsSignIn(entry.name.clone()));
        }
        let folder = self.models_folder(entry.kind);
        if bytes_left > 0 {
            let free = (self.jobs.free_space)(&folder);
            space::check(&folder, bytes_left, free).map_err(|e| GetError::Failed(e.to_string()))?;
        }
        let report = |p: Progress| {
            self.jobs.set(
                id,
                Availability::Downloading {
                    done: p.bytes_done,
                    total: p.bytes_total,
                },
            );
            progress(p);
        };
        let gated_token = if entry.gated { token } else { None };
        match entry.kind {
            Kind::Chat => {
                let starter = starters.iter().find(|s| s.id == entry.id).ok_or_else(|| {
                    GetError::Failed(format!("{} cannot be downloaded.", entry.name))
                })?;
                let to_step = |step: slimllm_core::setup::Step| report(step.progress);
                download_model(&self.paths, starter, client, cancel, &to_step)
                    .await
                    .map_err(|e| map_download(e, &entry.name, &page))?;
                Ok(true)
            }
            Kind::Audio => {
                self.get_audio(&entry, client, cancel, &report).await?;
                Ok(false)
            }
            Kind::Voice => {
                self.get_voice(&entry, gated_token.as_deref(), client, cancel, &report)
                    .await?;
                Ok(false)
            }
            Kind::Image => {
                self.get_image(&entry, client, cancel, &report).await?;
                Ok(false)
            }
        }
    }

    pub(super) fn models_folder(&self, kind: Kind) -> PathBuf {
        match kind {
            Kind::Audio => self
                .config
                .audio
                .resolve_models_dir(self.paths.install_dir()),
            Kind::Voice => self
                .config
                .voice
                .resolve_models_dir(self.paths.install_dir()),
            Kind::Chat => self.paths.models_dir().to_path_buf(),
            Kind::Image => self
                .config
                .images
                .models_dir(self.paths.models_dir(), self.paths.install_dir()),
        }
    }

    /// Downloads the parts of the Image bundle into `<images folder>/<id>` and records that
    /// folder in the config file. Parts already there with the right size and hash are
    /// skipped. The parts are public: no token.
    async fn get_image(
        &self,
        entry: &Entry,
        client: &reqwest::Client,
        cancel: &Cancel,
        report: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<(), GetError> {
        let base = self.models_folder(Kind::Image);
        // Before the download, so a part-finished one is found again by a newer version.
        if self.config.images.models_dir.is_none()
            && let Some(path) = &self.config_path
            && let Err(error) = slimllm_core::images_config::remember_models_dir(path, &base)
        {
            tracing::warn!("cannot remember the picture models folder: {error}");
        }
        link_shared_parts(entry, &base);
        fetch_files(entry, &base, None, client, cancel, report).await
    }

    #[cfg(feature = "audio")]
    async fn get_audio(
        &self,
        entry: &Entry,
        client: &reqwest::Client,
        cancel: &Cancel,
        report: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<(), GetError> {
        use slimllm_audio::error::AudioError;
        let data = self.paths.data_dir();
        let models = self.models_folder(Kind::Audio);
        let page = entry.page.clone().unwrap_or_default();
        slimllm_audio::install::install(&entry.id, &models, data, client, cancel, report)
            .await
            .map_err(|e| match e {
                AudioError::NeedsSignIn(_) => GetError::NeedsSignIn(entry.name.clone()),
                AudioError::NeedsTerms(_) => GetError::NeedsTerms {
                    name: entry.name.clone(),
                    page,
                },
                AudioError::Cancelled => GetError::Cancelled,
                other => GetError::Failed(other.to_string()),
            })
    }

    #[cfg(not(feature = "audio"))]
    #[allow(clippy::unused_async, clippy::unused_self)]
    async fn get_audio(
        &self,
        _entry: &Entry,
        _client: &reqwest::Client,
        _cancel: &Cancel,
        _report: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<(), GetError> {
        Err(GetError::Failed("This build has no Audio.".into()))
    }

    #[cfg(feature = "voice")]
    async fn get_voice(
        &self,
        entry: &Entry,
        token: Option<&str>,
        client: &reqwest::Client,
        cancel: &Cancel,
        report: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<(), GetError> {
        let models = self.models_folder(Kind::Voice);
        write_bundled(entry, &models)?;
        fetch_files(entry, &models, token, client, cancel, report).await
    }

    #[cfg(not(feature = "voice"))]
    #[allow(clippy::unused_async, clippy::unused_self)]
    async fn get_voice(
        &self,
        _entry: &Entry,
        _token: Option<&str>,
        _client: &reqwest::Client,
        _cancel: &Cancel,
        _report: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<(), GetError> {
        Err(GetError::Failed("This build has no Voice.".into()))
    }
}

fn map_download(error: DownloadError, name: &str, page: &str) -> GetError {
    match error {
        DownloadError::NeedsSignIn(_) => GetError::NeedsSignIn(name.to_owned()),
        DownloadError::NeedsTerms(_) => GetError::NeedsTerms {
            name: name.to_owned(),
            page: page.to_owned(),
        },
        DownloadError::Cancelled => GetError::Cancelled,
        other => GetError::Failed(other.to_string()),
    }
}

/// Downloads every file of `entry` that has a `url` into `base/<file path>`. The token goes
/// to the server only when given (gated models).
pub(super) async fn fetch_files(
    entry: &Entry,
    base: &Path,
    token: Option<&str>,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<(), GetError> {
    let mut files = Vec::new();
    for file in entry.files.iter().filter(|f| !f.url.is_empty()) {
        let relative = Path::new(&file.path);
        if !stays_inside(relative) {
            return Err(GetError::Failed(format!(
                "unsafe file path in the model list: {}",
                file.path
            )));
        }
        files.push(DownloadFile {
            path: file.path.clone(),
            url: file.url.clone(),
            dest: base.join(relative),
            bytes: file.bytes,
            sha256: file.sha256.to_ascii_lowercase(),
        });
    }
    let page = entry.page.clone().unwrap_or_default();
    download::download(
        &files,
        client,
        token,
        cancel,
        download::STALL_LIMIT,
        progress,
    )
    .await
    .map_err(|e| map_download(e, &entry.name, &page))
}

/// Writes the files that have no `url` from the copies built into the program. A different file
/// of that name is refused, never replaced; one that differs only in its line ends is ours.
#[cfg(feature = "voice")]
fn write_bundled(entry: &Entry, models: &Path) -> Result<(), GetError> {
    let manifest = slimllm_voice::manifest::Manifest::built_in()
        .map_err(|e| GetError::Failed(e.to_string()))?;
    let Some(spec) = manifest.model(&entry.id) else {
        return Ok(());
    };
    for file in entry.files.iter().filter(|f| f.url.is_empty()) {
        let dest = models.join(&file.path);
        if std::fs::metadata(&dest).is_ok_and(|m| m.len() == file.bytes) {
            continue;
        }
        let source = spec
            .files
            .iter()
            .find(|f| format!("{}/{}", spec.dir, f.path) == file.path)
            .map(|f| f.source_in_repo.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| GetError::Failed(format!("{} has no source.", file.path)))?;
        let bytes = slimllm_voice::manifest::bundled_file(source)
            .map_err(|e| GetError::Failed(e.to_string()))?;
        if let Ok(mut here) = std::fs::read(&dest) {
            here.retain(|b| *b != b'\r');
            if here != bytes {
                return Err(GetError::Failed(format!(
                    "{} exists but is not the expected file; move it away, then download again",
                    dest.display()
                )));
            }
        }
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(|e| GetError::Failed(e.to_string()))?;
        }
        std::fs::write(&dest, bytes).map_err(|e| GetError::Failed(e.to_string()))?;
    }
    Ok(())
}

/// Picture models share their encoder files. A file another model already has (same name
/// and size) is linked into this one's folder, so it is not downloaded again.
fn link_shared_parts(entry: &Entry, base: &std::path::Path) {
    let others: Vec<_> = std::fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|path| path.is_dir())
        .collect();
    for file in &entry.files {
        let dest = base.join(&file.path);
        let Some((_, rest)) = file.path.split_once('/') else {
            continue;
        };
        if dest.exists() || file.bytes < 1_000_000 {
            continue;
        }
        let found = others
            .iter()
            .map(|dir| dir.join(rest))
            .find(|path| std::fs::metadata(path).is_ok_and(|m| m.len() == file.bytes));
        if let (Some(from), Some(parent)) = (found, dest.parent()) {
            // A failed link only means the file is downloaded as usual.
            let _ = std::fs::create_dir_all(parent).and_then(|()| std::fs::hard_link(from, &dest));
        }
    }
}

#[cfg(test)]
#[path = "get_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "get_image_tests.rs"]
mod image_tests;
