//! Updates from this project's GitHub releases: is there a newer version, and put it in place.
//!
//! A release is tagged `v<major>.<minor>.<patch>` and carries `slimllm-<version>-<os>-update.zip`
//! holding the program files. Nothing is downloaded until the person asks. The file must match
//! the size and SHA-256 GitHub reports for it. Each file it replaces is first renamed aside
//! (Windows allows that while the program runs) and put back if anything fails. Running programs
//! keep the old version until they are started again.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::download::{self, Cancel, DownloadFile, Progress};

/// Where the newest release is described.
#[cfg(target_os = "macos")]
pub const DEFAULT_FEED: &str = "";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_FEED: &str = "https://api.github.com/repos/scotttheis/SlimLLM/releases/latest";

/// What a replaced program file is renamed to (plus a number).
const ASIDE: &str = ".replaced-";
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// No program file is anywhere near this large; a bigger one means a damaged archive.
const MAX_FILE: u64 = 2 << 30;

/// `[updates]` in slimllm.toml.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct UpdatesConfig {
    /// The release address that is asked. Empty: never ask, never update.
    pub feed: String,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            feed: DEFAULT_FEED.to_owned(),
        }
    }
}

/// A newer version that has a download for this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub version: String,
    /// The release's own description.
    pub notes: String,
    /// The release's web page.
    pub page: String,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

/// The three numbers, and whether it is a pre-release ("0.1.0-beta.1" is a beta of 0.1.0).
fn numbers(version: &str) -> Option<([u64; 3], bool)> {
    let version = version.trim().trim_start_matches('v');
    let (core, pre) = match version.split_once('-') {
        Some((core, _)) => (core, true),
        None => (version, false),
    };
    let mut parts = core.split('.');
    let mut out = [0; 3];
    for slot in &mut out {
        *slot = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some((out, pre))
}

/// Whether `latest` is a later version than `current`.
#[must_use]
pub fn newer(latest: &str, current: &str) -> bool {
    // A pre-release sorts just below its own release.
    matches!(
        (numbers(latest), numbers(current)),
        (Some((a, a_pre)), Some((b, b_pre))) if (a, !a_pre) > (b, !b_pre)
    )
}

/// The offer in a release description, if it is newer than `current` and has this computer's
/// file. Drafts and pre-releases are never offered.
#[must_use]
pub fn offer_from(release: &Value, current: &str) -> Option<Offer> {
    let flag = |key: &str| release.get(key).and_then(Value::as_bool).unwrap_or(false);
    let text = |value: &Value, key: &str| value.get(key)?.as_str().map(str::to_owned);
    if flag("draft") || flag("prerelease") {
        return None;
    }
    let tag = text(release, "tag_name")?;
    if !newer(&tag, current) {
        return None;
    }
    let version = tag.trim_start_matches('v').to_owned();
    let wanted = format!("slimllm-{version}-{}-update.zip", std::env::consts::OS);
    let asset = release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|a| text(a, "name").as_deref() == Some(wanted.as_str()))?;
    let sha256 = text(asset, "digest")?
        .strip_prefix("sha256:")?
        .to_ascii_lowercase();
    Some(Offer {
        version,
        notes: text(release, "body").unwrap_or_default(),
        page: text(release, "html_url").unwrap_or_default(),
        url: text(asset, "browser_download_url")?,
        bytes: asset.get("size")?.as_u64()?,
        sha256,
    })
}

/// Asks `feed` for the newest release. `None`: up to date (or nothing released yet, or
/// checking is off).
pub async fn check(
    client: &reqwest::Client,
    feed: &str,
    current: &str,
) -> Result<Option<Offer>, String> {
    if cfg!(target_os = "macos") || feed.is_empty() {
        return Ok(None);
    }
    let response = client
        .get(feed)
        .header("Accept", "application/vnd.github+json")
        .timeout(CHECK_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("cannot reach {}: {e}", download::host(feed)))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!(
            "{} answered {}",
            download::host(feed),
            response.status()
        ));
    }
    let release = response
        .json::<Value>()
        .await
        .map_err(|e| format!("the release description could not be read: {e}"))?;
    Ok(offer_from(&release, current))
}

/// The folder the running program is in: the files an update replaces.
pub fn program_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the program: {e}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot find the program's folder".to_owned())
}

/// Downloads the offer into `staging` (emptied first) and replaces the files in `program_dir`.
/// Returns the names replaced. The new version runs from the next start.
pub async fn install(
    client: &reqwest::Client,
    offer: &Offer,
    program_dir: &Path,
    staging: &Path,
    cancel: &Cancel,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<Vec<String>, String> {
    if cfg!(target_os = "macos") {
        return Err("Automatic updates are disabled on macOS.".into());
    }
    let io = |e: std::io::Error| format!("the update could not be prepared: {e}");
    if staging.exists() {
        std::fs::remove_dir_all(staging).map_err(io)?;
    }
    let unpacked = staging.join("files");
    std::fs::create_dir_all(&unpacked).map_err(io)?;
    let archive = staging.join("update.zip");
    let file = DownloadFile {
        path: "the update".to_owned(),
        url: offer.url.clone(),
        dest: archive.clone(),
        bytes: offer.bytes,
        sha256: offer.sha256.clone(),
    };
    download::download(
        &[file],
        client,
        None,
        cancel,
        download::STALL_LIMIT,
        progress,
    )
    .await
    .map_err(|e| e.to_string())?;
    let program_dir = program_dir.to_path_buf();
    let staging = staging.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let main = format!("slimllm{}", std::env::consts::EXE_SUFFIX);
        let names = unpack(&archive, &unpacked, &main)?;
        swap(&unpacked, &program_dir, &names)?;
        let _ = std::fs::remove_dir_all(&staging);
        Ok(names)
    })
    .await
    .map_err(|e| format!("the update stopped: {e}"))?
}

/// A plain program file name: no folders, no drive, only what an update is made of.
fn plain_name(name: &str) -> bool {
    !name.contains(['/', '\\', ':'])
        && !name.starts_with('.')
        && [".exe", ".dll", ".txt"]
            .iter()
            .any(|end| name.to_ascii_lowercase().ends_with(end))
}

/// Unpacks the archive into `into`. It must hold the main program and nothing but plain files.
fn unpack(archive: &Path, into: &Path, main: &str) -> Result<Vec<String>, String> {
    let bad = |e: &dyn std::fmt::Display| format!("the update file is damaged: {e}");
    let file = std::fs::File::open(archive).map_err(|e| bad(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| bad(&e))?;
    let mut names = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| bad(&e))?;
        let name = entry.name().map_err(|e| bad(&e))?.into_owned();
        if !plain_name(&name) {
            return Err(bad(&format!("unexpected file {name}")));
        }
        let mut out = std::fs::File::create(into.join(&name)).map_err(|e| bad(&e))?;
        std::io::copy(&mut entry.take(MAX_FILE), &mut out).map_err(|e| bad(&e))?;
        names.push(name);
    }
    if !names.iter().any(|name| name == main) {
        return Err(bad(&format!("{main} is missing")));
    }
    Ok(names)
}

/// The first unused `<name>.replaced-N` beside `target`.
fn aside(target: &Path) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| target.with_file_name(format!("{name}{ASIDE}{n}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| target.to_path_buf())
}

/// Moves each old file aside and copies the new one in; on failure everything is put back.
fn swap(from: &Path, program_dir: &Path, names: &[String]) -> Result<(), String> {
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for name in names {
        let target = program_dir.join(name);
        let old = target.exists().then(|| aside(&target));
        let moved = match &old {
            Some(old) => std::fs::rename(&target, old),
            None => Ok(()),
        };
        let result = moved.and_then(|()| {
            done.push((target.clone(), old));
            std::fs::copy(from.join(name), &target).map(|_| ())
        });
        if let Err(error) = result {
            for (target, old) in done.into_iter().rev() {
                let _ = std::fs::remove_file(&target);
                if let Some(old) = old {
                    let _ = std::fs::rename(old, target);
                }
            }
            return Err(format!(
                "{name} could not be replaced ({error}); the old version is still in place"
            ));
        }
    }
    Ok(())
}

/// Deletes files an earlier update moved aside. One still in use stays for next time.
pub fn remove_leftovers(program_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(program_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some((original, number)) = name.rsplit_once(ASIDE)
            && plain_name(original)
            && number.parse::<u32>().is_ok()
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
