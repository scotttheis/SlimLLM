//! Installing and finding the image engine (stable-diffusion.cpp's `sd-server`, card 19.17).
//! Works like the chat engine: the pinned archive is downloaded, checked and unpacked into
//! `<data>/engine/<image_engine.dir>`, sharing `fetch_all` and `unpack` with `engine.rs`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::download::{Cancel, DownloadError};
use crate::paths::AppPaths;

use super::engine::{STAMP, engine_root, fetch_all, unpack};
use super::parts::Parts;
use super::{Stage, Step};

/// The program file name of sd-server on this platform.
fn image_program_name() -> &'static str {
    if cfg!(windows) {
        "sd-server.exe"
    } else {
        "sd-server"
    }
}

/// Where the pinned image engine is (or would be) installed.
#[must_use]
pub fn image_engine_dir(paths: &AppPaths, parts: &Parts) -> PathBuf {
    engine_root(paths).join(&parts.image_engine.dir)
}

/// Whether a file of the image engine archive is kept: the server, every library and every
/// text file (licences). `sd-cli` and the start scripts are left out.
#[must_use]
pub fn image_wanted_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "sd-server.exe"
        || lower == "sd-server"
        || lower.ends_with(".dll")
        || lower.ends_with(".dylib")
        || lower.ends_with(".txt")
}

/// The installed image engine program, if a finished install is there.
#[must_use]
pub fn installed_image_engine(paths: &AppPaths, parts: &Parts) -> Option<PathBuf> {
    let dir = image_engine_dir(paths, parts);
    let program = dir.join(image_program_name());
    (dir.join(STAMP).is_file() && program.is_file()).then_some(program)
}

/// Downloads, checks and unpacks the pinned image engine. Does nothing (returns the program)
/// when it is already installed.
pub async fn install_image_engine(
    paths: &AppPaths,
    parts: &Parts,
    platform: &str,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Step) + Send + Sync),
) -> Result<PathBuf, DownloadError> {
    if let Some(program) = installed_image_engine(paths, parts) {
        return Ok(program);
    }
    let assets = parts.image_engine_assets(platform);
    if assets.is_empty() {
        return Err(DownloadError::Failed(
            "Images is not available on this system yet".to_owned(),
        ));
    }
    let downloads = engine_root(paths).join("downloads-images");
    let archives = fetch_all(
        &assets,
        &downloads,
        (Stage::Engine, Stage::Unpacking),
        client,
        cancel,
        progress,
        &parts.image_engine.dir,
    )
    .await?;
    let dir = image_engine_dir(paths, parts);
    let release = parts.image_engine.release.clone();
    let program = tokio::task::spawn_blocking(move || {
        unpack(
            &archives,
            &dir,
            &release,
            image_program_name(),
            image_wanted_file,
        )
    })
    .await
    .map_err(|e| DownloadError::Failed(format!("unpacking the image engine stopped: {e}")))??;
    let _ = fs::remove_dir_all(&downloads);
    Ok(program)
}

/// The image engine program to start: `[images] engine` (when that file exists), then
/// `<exe_dir>/image-engine/sd-server(.exe)` (the release package), then the installed one.
#[must_use]
pub fn find_image_engine(
    config: &Config,
    paths: &AppPaths,
    parts: &Parts,
    exe_dir: &Path,
) -> Option<PathBuf> {
    if let Some(path) = config.images.engine.as_ref().filter(|p| p.is_file()) {
        return Some(path.clone());
    }
    let packaged = exe_dir.join("image-engine").join(image_program_name());
    if packaged.is_file() {
        return Some(packaged);
    }
    installed_image_engine(paths, parts)
}

#[cfg(test)]
#[path = "image_engine_tests.rs"]
mod tests;
