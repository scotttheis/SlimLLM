//! Downloads a speech model's files (task 9.18, AUDIO_PLAN §3.11): one file at a time into
//! `<models_dir>/<model dir>/`, each as `<file>.part` that is resumed with an HTTP range
//! request after an interruption, hash-checked, then renamed into place. Nothing is fetched
//! without a caller asking; a file already present with the right hash is skipped; a file
//! present with a different hash is refused, never overwritten (the project plan Rule 11). A gated model
//! answers 401/403 and becomes [`AudioError::NeedsSignIn`]. The token is sent only to the
//! download host and never logged.

use std::path::Path;
use std::time::Duration;

use slimllm_core::download::{self as core, DownloadError};
pub use slimllm_core::download::{DownloadFile, Progress, part_path};

use crate::error::AudioError;
use crate::manifest::{FileSpec, ModelSpec};
use crate::traits::Cancel;

type Result<T> = std::result::Result<T, AudioError>;

/// A download that receives nothing for this long stops (its `.part` file is kept for a resume).
#[cfg(not(test))]
const STALL_LIMIT: Duration = core::STALL_LIMIT;
#[cfg(test)]
const STALL_LIMIT: Duration = Duration::from_secs(2);

/// The URL of a manifest file: its own `url`, or the model repository at its pinned revision.
#[must_use]
pub fn file_url(spec: &ModelSpec, file: &FileSpec) -> String {
    file.url.clone().unwrap_or_else(|| {
        format!(
            "{}/resolve/{}/{}",
            spec.source.trim_end_matches('/'),
            spec.source_revision,
            file.path
        )
    })
}

/// The files of `spec` and where they go under `models_dir`.
pub fn plan(spec: &ModelSpec, models_dir: &Path) -> Result<Vec<DownloadFile>> {
    if spec.files.is_empty() {
        return Err(AudioError::Download(format!(
            "{} has no file list, so it cannot be downloaded",
            spec.name
        )));
    }
    let base = models_dir.join(&spec.dir);
    spec.files
        .iter()
        .map(|file| {
            let relative = Path::new(&file.path);
            if !core::stays_inside(relative) {
                return Err(AudioError::Download(format!(
                    "unsafe file path in the model list: {}",
                    file.path
                )));
            }
            Ok(DownloadFile {
                path: file.path.clone(),
                url: file_url(spec, file),
                dest: base.join(relative),
                bytes: file.bytes,
                sha256: file.sha256.to_ascii_lowercase(),
            })
        })
        .collect()
}

/// Fetches every file of `files` with the shared downloader (`slimllm_core::download`).
/// `progress` is called often; `cancel` is checked between chunks and leaves the `.part` file
/// for a later resume.
pub async fn download(
    files: &[DownloadFile],
    client: &reqwest::Client,
    token: Option<&str>,
    cancel: &Cancel,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<()> {
    core::download(files, client, token, cancel, STALL_LIMIT, progress)
        .await
        .map_err(|e| match e {
            DownloadError::Io(e) => AudioError::Io(e),
            DownloadError::Cancelled => AudioError::Cancelled,
            DownloadError::NeedsSignIn(path) => AudioError::NeedsSignIn(path),
            DownloadError::NeedsTerms(path) => AudioError::NeedsTerms(path),
            DownloadError::Failed(text) => AudioError::Download(text),
        })
}

#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
