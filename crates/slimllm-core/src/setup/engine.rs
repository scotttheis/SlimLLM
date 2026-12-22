//! Installing and finding the chat engine (task 18.1). The pinned llama.cpp archives are
//! downloaded into `<data>/engine/downloads`, checked, and only the files llama-server needs
//! are unpacked into `<data>/engine/<release dir>` (first into a `.tmp` folder, renamed when
//! complete, so a half-unpacked engine is never used). A small stamp file marks a finished
//! install; the archives are then deleted. Afterwards everything works offline.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::download::{self, Cancel, DownloadError, DownloadFile, Progress};
use crate::paths::AppPaths;

use super::parts::{EngineAsset, Parts};
use super::{Stage, Step};

/// The file that marks a finished engine install.
pub const STAMP: &str = "slimllm-engine.json";

#[derive(Debug, Serialize, Deserialize)]
struct Stamp {
    format_version: u32,
    release: String,
    files: Vec<String>,
}

/// The program file name of llama-server on this platform.
#[must_use]
pub fn server_file_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// `<install>/engine`.
#[must_use]
pub fn engine_root(paths: &AppPaths) -> PathBuf {
    paths.install_dir().join("engine")
}

/// Where the pinned engine is (or would be) installed.
#[must_use]
pub fn engine_dir(paths: &AppPaths, parts: &Parts) -> PathBuf {
    engine_root(paths).join(&parts.engine.dir)
}

/// The installed engine program, if a finished install is there.
#[must_use]
pub fn installed_engine(paths: &AppPaths, parts: &Parts) -> Option<PathBuf> {
    let dir = engine_dir(paths, parts);
    let program = dir.join(server_file_name());
    (dir.join(STAMP).is_file() && program.is_file()).then_some(program)
}

/// The program SlimLLM starts for `command` from the config. A path is used as written. A bare
/// name (the default `llama-server`) means the engine SlimLLM installed, when there is one;
/// otherwise the name is looked up on PATH as before.
#[must_use]
pub fn engine_program(command: &Path, paths: &AppPaths, parts: &Parts) -> PathBuf {
    if command.components().count() == 1
        && !command.is_absolute()
        && let Some(installed) = installed_engine(paths, parts)
    {
        return installed;
    }
    command.to_path_buf()
}

/// Whether llama-server (and its `-impl` library) or another file is kept when unpacking.
/// Other tools in the archive (`llama-cli`, `llama-bench`, ...) are left out: SlimLLM only
/// runs the server, and every library a backend may load is kept.
#[must_use]
pub fn wanted_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "llama-server.exe" || lower == "llama-server" || lower.starts_with("license") {
        return true;
    }
    let is_library = lower.ends_with(".dll")
        || lower.ends_with(".dylib")
        || lower.ends_with(".so")
        || lower.contains(".so.");
    if !is_library {
        return false;
    }
    // Each tool has its own implementation library. Keep the server's.
    let library = lower.strip_prefix("lib").unwrap_or(&lower);
    match library.strip_prefix("llama-") {
        Some(rest) if rest.contains("-impl.") => rest.starts_with("server-impl."),
        _ => true,
    }
}

/// Downloads, checks and unpacks the pinned engine for this computer. Does nothing (returns
/// the program) when it is already installed. `progress` hears plain steps.
pub async fn install_engine(
    paths: &AppPaths,
    parts: &Parts,
    platform: &str,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Step) + Send + Sync),
) -> Result<PathBuf, DownloadError> {
    if let Some(program) = installed_engine(paths, parts) {
        return Ok(program);
    }
    let assets = parts.engine_assets(platform);
    if assets.is_empty() {
        return Err(DownloadError::Failed(format!(
            "there is no ready-made engine download for this computer ({platform}). Get \
             llama.cpp {} from {} or build it, then set [engine] command to its llama-server",
            parts.engine.release, parts.engine.page
        )));
    }
    let downloads = engine_root(paths).join("downloads");
    let stages = (Stage::Engine, Stage::Unpacking);
    let archives = fetch_all(
        &assets,
        &downloads,
        stages,
        client,
        cancel,
        progress,
        &parts.engine.dir,
    )
    .await?;
    let dir = engine_dir(paths, parts);
    let release = parts.engine.release.clone();
    let program = tokio::task::spawn_blocking(move || {
        unpack(&archives, &dir, &release, server_file_name(), wanted_file)
    })
    .await
    .map_err(|e| DownloadError::Failed(format!("unpacking the engine stopped: {e}")))??;
    // The archives are not needed once the engine is unpacked (about 0.7 GB).
    let _ = fs::remove_dir_all(&downloads);
    Ok(program)
}

/// Downloads every archive into `downloads` with one running total, then reports the
/// unpacking stage (`stages`: download, unpack). Returns the archive paths in order.
pub(super) async fn fetch_all(
    assets: &[&EngineAsset],
    downloads: &Path,
    stages: (Stage, Stage),
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Step) + Send + Sync),
    unpack_name: &str,
) -> Result<Vec<PathBuf>, DownloadError> {
    let total: u64 = assets.iter().map(|a| a.bytes).sum();
    let mut done = 0u64;
    let mut archives = Vec::new();
    for (index, asset) in assets.iter().enumerate() {
        let dest = downloads.join(&asset.file);
        let base = done;
        let report = |p: Progress| {
            progress(Step {
                stage: stages.0,
                progress: Progress {
                    file: p.file,
                    files_done: index + p.files_done,
                    files_total: assets.len(),
                    bytes_done: base + p.bytes_done,
                    bytes_total: total,
                },
            });
        };
        fetch_asset(asset, &dest, client, cancel, &report).await?;
        done += asset.bytes;
        archives.push(dest);
    }
    progress(Step {
        stage: stages.1,
        progress: Progress {
            file: unpack_name.to_owned(),
            files_done: assets.len(),
            files_total: assets.len(),
            bytes_done: total,
            bytes_total: total,
        },
    });
    Ok(archives)
}

/// One archive, trying each URL in turn (a copy is tried when the first host fails). A
/// cancel or a size/hash mismatch is not retried elsewhere.
async fn fetch_asset(
    asset: &EngineAsset,
    dest: &Path,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<(), DownloadError> {
    let mut last = DownloadError::Failed(format!("{} has no download address", asset.file));
    for url in &asset.urls {
        let file = DownloadFile {
            path: asset.file.clone(),
            url: url.clone(),
            dest: dest.to_path_buf(),
            bytes: asset.bytes,
            sha256: asset.sha256.to_ascii_lowercase(),
        };
        let files = [file];
        match download::download(
            &files,
            client,
            None,
            cancel,
            download::STALL_LIMIT,
            progress,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(e @ (DownloadError::Cancelled | DownloadError::Io(_))) => return Err(e),
            Err(e) => {
                tracing::warn!("engine download from {} failed: {e}", download::host(url));
                last = e;
            }
        }
    }
    Err(last)
}

/// Unpacks the wanted files of every archive into `dir` (through `<dir>.tmp`) and writes the
/// stamp. Returns the engine program.
pub fn unpack(
    archives: &[PathBuf],
    dir: &Path,
    release: &str,
    program: &str,
    wanted: fn(&str) -> bool,
) -> Result<PathBuf, DownloadError> {
    unpack_with(archives, dir, release, &[program], &wanted)?;
    Ok(dir.join(program))
}

/// Unpacks the files `wanted` keeps from every archive into `dir` (through `<dir>.tmp`, so a
/// half-finished folder is never used), refuses the result when a `required` file is
/// missing, and writes the stamp.
pub(super) fn unpack_with(
    archives: &[PathBuf],
    dir: &Path,
    release: &str,
    required: &[&str],
    wanted: &dyn Fn(&str) -> bool,
) -> Result<(), DownloadError> {
    let mut tmp = dir.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    if tmp.exists() {
        fs::remove_dir_all(&tmp)?;
    }
    fs::create_dir_all(&tmp)?;
    let mut files = Vec::new();
    for archive in archives {
        if let Err(error) = unpack_one(archive, &tmp, wanted, &mut files) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(error);
        }
    }
    if let Some(absent) = required.iter().find(|name| !tmp.join(name).is_file()) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(DownloadError::Failed(format!(
            "the download has no {absent}; it was not installed"
        )));
    }
    files.sort();
    let stamp = Stamp {
        format_version: 1,
        release: release.to_owned(),
        files,
    };
    let text = serde_json::to_string_pretty(&stamp)
        .map_err(|e| DownloadError::Failed(format!("cannot write the engine stamp: {e}")))?;
    fs::write(tmp.join(STAMP), text)?;
    if dir.exists() {
        // An unfinished older attempt (no stamp, or it would have been used). Ours to replace.
        fs::remove_dir_all(dir)?;
    }
    fs::rename(&tmp, dir)?;
    Ok(())
}

fn unpack_one(
    archive: &Path,
    into: &Path,
    wanted: &dyn Fn(&str) -> bool,
    files: &mut Vec<String>,
) -> Result<(), DownloadError> {
    #[cfg(target_os = "macos")]
    if archive.extension() == Some(OsStr::new("gz")) {
        return super::macos_archive::unpack(archive, into, wanted, files);
    }

    let bad = |e: zip::result::ZipError| {
        DownloadError::Failed(format!("cannot read {}: {e}", archive.display()))
    };
    let mut zip = zip::ZipArchive::new(File::open(archive)?).map_err(bad)?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(bad)?;
        if entry.is_dir() {
            continue;
        }
        // Only the file name is used: the engine is one flat folder, and a name with folder
        // parts can never write outside it.
        let Some(name) = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(OsStr::to_os_string))
        else {
            continue;
        };
        let Some(text) = name.to_str().map(str::to_owned) else {
            continue;
        };
        if !wanted(&text) {
            continue;
        }
        let mut out = File::create(into.join(&name))?;
        io::copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        if text == "llama-server" || text == "sd-server" {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(into.join(&name), fs::Permissions::from_mode(0o755))?;
        }
        files.push(text);
    }
    Ok(())
}
