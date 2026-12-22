//! NVIDIA's CUDA libraries for Audio on the graphics card (task 18.5). `slimllm.exe` loads
//! cuBLAS and cuRAND only when Audio first uses the GPU (`crate::cuda_libs`). A PC without the
//! CUDA toolkit lacks them, so setup offers NVIDIA's own redistributable archives (pinned in
//! `parts.toml`, checked by size and SHA-256) and unpacks just those library files into
//! `<install>/cuda/<version>`. `crate::cuda_libs` loads them from there before anything else.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::download::{Cancel, DownloadError};
use crate::paths::AppPaths;

use super::engine::{STAMP, fetch_all, unpack_with};
use super::parts::Parts;
use super::{Stage, Step};

/// `<install>/cuda/<version dir>`, where setup puts the libraries.
#[must_use]
pub fn cuda_dir(install_dir: &Path, parts: &Parts) -> PathBuf {
    install_dir.join("cuda").join(&parts.cuda.dir)
}

/// The installed library folder, when a finished install with every file is there.
#[must_use]
pub fn installed_cuda(install_dir: &Path, parts: &Parts) -> Option<PathBuf> {
    let dir = cuda_dir(install_dir, parts);
    let complete =
        dir.join(STAMP).is_file() && parts.cuda.files.iter().all(|f| dir.join(f).is_file());
    complete.then_some(dir)
}

/// Where Audio's graphics card libraries come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CudaSource {
    /// The copy setup installed into the install folder.
    Installed,
    /// Found where Windows looks anyway (the program's folder, System32, PATH: a CUDA toolkit),
    /// or linked normally (other systems).
    Found,
    /// Not there; Audio on the GPU says so and offers the download.
    Missing,
}

/// What Audio on the graphics card still needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AudioGpuStatus {
    pub source: CudaSource,
    /// The CUDA version setup installs.
    pub version: String,
    /// Library files that were not found (empty unless `source` is missing).
    pub missing: Vec<String>,
    /// Bytes to download for them (0 unless missing and a download exists).
    pub download_bytes: u64,
    /// True when this computer has an automatic download.
    pub download_available: bool,
}

/// Whether Audio's GPU libraries are there, without loading them (loading cuBLAS reads
/// about 0.6 GB, too much for a status check).
#[must_use]
pub fn audio_gpu_status(install_dir: &Path, parts: &Parts, platform: &str) -> AudioGpuStatus {
    #[cfg(target_os = "macos")]
    if platform.starts_with("macos-") {
        return AudioGpuStatus {
            source: CudaSource::Found,
            version: "Metal".into(),
            missing: Vec::new(),
            download_bytes: 0,
            download_available: false,
        };
    }
    let assets = parts.cuda_assets(platform);
    let missing: Vec<String> = if !cfg!(windows) || installed_cuda(install_dir, parts).is_some() {
        Vec::new()
    } else {
        parts
            .cuda
            .files
            .iter()
            .filter(|f| !found_where_windows_looks(f))
            .cloned()
            .collect()
    };
    let source = if installed_cuda(install_dir, parts).is_some() {
        CudaSource::Installed
    } else if missing.is_empty() {
        CudaSource::Found
    } else {
        CudaSource::Missing
    };
    let download_bytes = if source == CudaSource::Missing {
        assets.iter().map(|a| a.bytes).sum()
    } else {
        0
    };
    AudioGpuStatus {
        source,
        version: parts.cuda.version.clone(),
        missing,
        download_bytes,
        download_available: !assets.is_empty(),
    }
}

/// A library in the folders Windows searches for a plain name: the program's folder,
/// System32, Windows, then PATH.
fn found_where_windows_looks(name: &str) -> bool {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        dirs.push(dir);
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        let root = PathBuf::from(root);
        dirs.push(root.join("System32"));
        dirs.push(root);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.iter().any(|dir| dir.join(name).is_file())
}

/// Downloads, checks and unpacks the pinned CUDA libraries. Does nothing (returns the folder)
/// when they are already installed or when using the system Metal libraries on macOS.
pub async fn install_cuda(
    paths: &AppPaths,
    parts: &Parts,
    platform: &str,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Step) + Send + Sync),
) -> Result<PathBuf, DownloadError> {
    #[cfg(target_os = "macos")]
    if platform.starts_with("macos-") {
        return Ok(paths.install_dir().to_path_buf());
    }
    if let Some(dir) = installed_cuda(paths.install_dir(), parts) {
        return Ok(dir);
    }
    let assets = parts.cuda_assets(platform);
    if assets.is_empty() {
        return Err(DownloadError::Failed(format!(
            "there is no download of NVIDIA's CUDA libraries for this computer ({platform}); \
             install the NVIDIA CUDA Toolkit {} instead",
            parts.cuda.version
        )));
    }
    let downloads = paths.install_dir().join("cuda").join("downloads");
    let stages = (Stage::AudioGpu, Stage::AudioGpuUnpacking);
    let archives = fetch_all(
        &assets,
        &downloads,
        stages,
        client,
        cancel,
        progress,
        &parts.cuda.dir,
    )
    .await?;
    let dir = cuda_dir(paths.install_dir(), parts);
    let files = parts.cuda.files.clone();
    let version = parts.cuda.version.clone();
    let into = dir.clone();
    tokio::task::spawn_blocking(move || unpack_cuda(&archives, &into, &version, &files))
        .await
        .map_err(|e| {
            DownloadError::Failed(format!("unpacking the CUDA libraries stopped: {e}"))
        })??;
    // The archives (0.46 GB) are not needed once the libraries are unpacked.
    let _ = fs::remove_dir_all(&downloads);
    Ok(dir)
}

/// Unpacks exactly `files` (by file name, case ignored) from the archives into `dir`.
pub fn unpack_cuda(
    archives: &[PathBuf],
    dir: &Path,
    version: &str,
    files: &[String],
) -> Result<(), DownloadError> {
    let required: Vec<&str> = files.iter().map(String::as_str).collect();
    let wanted = |name: &str| files.iter().any(|f| f.eq_ignore_ascii_case(name));
    unpack_with(archives, dir, version, &required, &wanted)
}

#[cfg(test)]
#[path = "cuda_tests.rs"]
mod tests;
