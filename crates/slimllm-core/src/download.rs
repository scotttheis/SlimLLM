//! Resumable, SHA-256-checked file downloads, shared by Audio's model picker (task 9.18) and
//! first-run setup (task 18.1). One file at a time, each written as `<file>.part`, resumed with
//! an HTTP range request after an interruption, hash-checked, then renamed into place. A file
//! already present with the right hash is skipped; one present with a different hash is
//! refused, never overwritten (the project plan Rule 11). A server answering 401/403 becomes
//! [`DownloadError::NeedsSignIn`]. A token is sent only to the download host and never logged.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// How often a waiting download checks for Cancel.
const CANCEL_POLL: Duration = Duration::from_millis(200);
/// A download that receives nothing for this long stops (its `.part` file is kept for a resume).
pub const STALL_LIMIT: Duration = Duration::from_secs(60);

/// Why a download stopped.
#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The user pressed Cancel: not a failure. The `.part` file stays for a resume.
    #[error("cancelled")]
    Cancelled,
    /// The server wants a sign-in for this file (its path is the payload).
    #[error("{0} needs a sign-in")]
    NeedsSignIn(String),
    /// A token was sent and the server still said no: the model's terms are not accepted yet.
    #[error("{0} needs its terms accepted on Hugging Face")]
    NeedsTerms(String),
    /// Anything else, in plain words.
    #[error("{0}")]
    Failed(String),
}

type Result<T> = std::result::Result<T, DownloadError>;

/// A flag a window, worker or tool sets to stop work between chunks. Clones share it.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Clears the flag so the same handle can be used for the next job.
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// One file to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadFile {
    pub path: String,
    pub url: String,
    pub dest: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

/// Where a download stands, for progress bars and status tools.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Progress {
    pub file: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// Fetches every file of `files`. `progress` is called often; `cancel` is checked between
/// chunks and leaves the `.part` file for a later resume. A connection that delivers nothing
/// for `stall_limit` stops with an error (the `.part` file is kept).
pub async fn download(
    files: &[DownloadFile],
    client: &reqwest::Client,
    token: Option<&str>,
    cancel: &Cancel,
    stall_limit: Duration,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<()> {
    let bytes_total = files.iter().map(|f| f.bytes).sum();
    let mut state = Progress {
        files_total: files.len(),
        bytes_total,
        ..Progress::default()
    };
    for file in files {
        state.file.clone_from(&file.path);
        progress(state.clone());
        let before = state.bytes_done;
        fetch_one(file, client, token, cancel, stall_limit, &mut |done| {
            state.bytes_done = before + done;
            progress(state.clone());
        })
        .await?;
        state.bytes_done = before + file.bytes;
        state.files_done += 1;
        progress(state.clone());
    }
    Ok(())
}

async fn fetch_one(
    file: &DownloadFile,
    client: &reqwest::Client,
    token: Option<&str>,
    cancel: &Cancel,
    stall_limit: Duration,
    on_bytes: &mut (dyn FnMut(u64) + Send),
) -> Result<()> {
    if file.dest.exists() {
        return if hash_file_until(&file.dest, cancel)? == file.sha256 {
            on_bytes(file.bytes);
            Ok(())
        } else {
            Err(DownloadError::Failed(format!(
                "{} exists but is not the expected file; move it away, then download again",
                file.dest.display()
            )))
        };
    }
    if let Some(dir) = file.dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = part_path(&file.dest);
    let mut hasher = Sha256::new();
    let mut have = 0u64;
    if part.exists() {
        have = hash_into(&part, &mut hasher, cancel)?;
        if have > file.bytes {
            std::fs::remove_file(&part)?;
            hasher = Sha256::new();
            have = 0;
        }
    }
    let mut request = client.get(&file.url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if have > 0 && have < file.bytes {
        request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    if have < file.bytes || file.bytes == 0 {
        let mut response = answer(request, &file.url, cancel, stall_limit).await?;
        let status = response.status();
        if status == reqwest::StatusCode::FORBIDDEN && token.is_some() {
            return Err(DownloadError::NeedsTerms(file.path.clone()));
        }
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(DownloadError::NeedsSignIn(file.path.clone()));
        }
        if !status.is_success() {
            return Err(DownloadError::Failed(format!(
                "{} answered {status} for {}",
                host(&file.url),
                file.path
            )));
        }
        // A server that ignores the range sends the whole file again: start over.
        if have > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
            hasher = Sha256::new();
            have = 0;
            File::create(&part)?;
        }
        let mut out = OpenOptions::new().create(true).append(true).open(&part)?;
        on_bytes(have);
        // Wait for data in short slices so Cancel works on a connection that has gone quiet,
        // and give up on one that stays quiet (the client has no read timeout of its own).
        let mut quiet = Duration::ZERO;
        loop {
            if cancel.is_cancelled() {
                out.flush()?;
                return Err(DownloadError::Cancelled);
            }
            let chunk = match tokio::time::timeout(CANCEL_POLL, response.chunk()).await {
                Err(_) => {
                    quiet += CANCEL_POLL;
                    if quiet >= stall_limit {
                        out.flush()?;
                        return Err(DownloadError::Failed(format!(
                            "the download of {} received nothing for {} s; try again to resume it",
                            file.path,
                            stall_limit.as_secs()
                        )));
                    }
                    continue;
                }
                Ok(chunk) => chunk.map_err(|e| {
                    let e = e.without_url();
                    DownloadError::Failed(format!("the download of {} broke off: {e}", file.path))
                })?,
            };
            let Some(chunk) = chunk else {
                break;
            };
            quiet = Duration::ZERO;
            out.write_all(&chunk)?;
            hasher.update(&chunk);
            have += chunk.len() as u64;
            on_bytes(have);
        }
        out.sync_all()?;
    }
    let actual = hex::encode(hasher.finalize());
    if have != file.bytes || actual != file.sha256 {
        std::fs::remove_file(&part)?;
        return Err(DownloadError::Failed(format!(
            "{} did not match its pinned size and hash ({have} of {} bytes, or a different \
             hash); it was removed, try again",
            file.path, file.bytes
        )));
    }
    std::fs::rename(&part, &file.dest)?;
    Ok(())
}

/// Sends the request and waits for the answer, so that Cancel and the stall limit also work on
/// a server that accepts the connection and then says nothing. Errors name only the host: after
/// a redirect the full address is a signed one.
async fn answer(
    request: reqwest::RequestBuilder,
    url: &str,
    cancel: &Cancel,
    stall_limit: Duration,
) -> Result<reqwest::Response> {
    let sending = request.send();
    tokio::pin!(sending);
    let mut quiet = Duration::ZERO;
    loop {
        if cancel.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        if let Ok(answer) = tokio::time::timeout(CANCEL_POLL, &mut sending).await {
            return answer.map_err(|e| {
                let e = e.without_url();
                DownloadError::Failed(format!("cannot reach {}: {e}", host(url)))
            });
        }
        quiet += CANCEL_POLL;
        if quiet >= stall_limit {
            return Err(DownloadError::Failed(format!(
                "{} did not answer for {} s; try again",
                host(url),
                stall_limit.as_secs()
            )));
        }
    }
}

/// Whether a path from a model list stays inside the folder it is joined to: no `..`, no root,
/// no drive letter (on Windows `C:x` and `\\x` are not "absolute" but still leave the folder).
#[must_use]
pub fn stays_inside(relative: &Path) -> bool {
    relative
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// `<file>.part` next to the destination.
#[must_use]
pub fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// The SHA-256 of a file, lower-case hex.
pub fn hash_file(path: &Path) -> std::io::Result<String> {
    match hash_file_until(path, &Cancel::new()) {
        Ok(hash) => Ok(hash),
        Err(DownloadError::Io(error)) => Err(error),
        Err(other) => Err(std::io::Error::other(other)),
    }
}

/// [`hash_file`], stopped by `cancel` (an 18 GB file takes a while).
pub fn hash_file_until(path: &Path, cancel: &Cancel) -> Result<String> {
    let mut hasher = Sha256::new();
    hash_into(path, &mut hasher, cancel)?;
    Ok(hex::encode(hasher.finalize()))
}

fn hash_into(path: &Path, hasher: &mut Sha256, cancel: &Cancel) -> Result<u64> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(total);
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
}

/// Only the host goes into messages: a URL never carries a token, but keep messages short.
#[must_use]
pub fn host(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_paths_must_stay_inside_their_folder() {
        for good in ["a.gguf", "dir/a.bin", "./a"] {
            assert!(stays_inside(Path::new(good)), "{good}");
        }
        for bad in ["../a", "dir/../../a", "/a"] {
            assert!(!stays_inside(Path::new(bad)), "{bad}");
        }
        #[cfg(windows)]
        for bad in ["C:a", "C:\\a", "\\a"] {
            assert!(!stays_inside(Path::new(bad)), "{bad}");
        }
    }

    #[test]
    fn a_cancelled_hash_stops() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        std::fs::write(&file, b"x").unwrap();
        let cancel = Cancel::new();
        assert!(hash_file_until(&file, &cancel).is_ok());
        cancel.cancel();
        assert!(matches!(
            hash_file_until(&file, &cancel),
            Err(DownloadError::Cancelled)
        ));
    }
}
