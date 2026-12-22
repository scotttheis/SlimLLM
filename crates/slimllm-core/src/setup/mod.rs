//! First-run setup (task 18.1, the project plan Phase 18): a person downloads only SlimLLM, and it
//! fetches the pinned chat engine and a starter chat model itself, with the shared resumable,
//! SHA-256-checked downloader (`crate::download`). The CLI (`slimllm setup`), the MCP tools
//! (`setup_status`, `setup_install`, `setup_cancel`) and the desktop app's first-run screen
//! are front ends of this module.

mod cuda;
mod engine;
mod image_engine;
#[cfg(target_os = "macos")]
mod macos_archive;
mod parts;
mod runtime;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::Config;
use crate::download::{self, Cancel, DownloadError, DownloadFile, Progress};
use crate::paths::AppPaths;

pub use cuda::{
    AudioGpuStatus, CudaSource, audio_gpu_status, cuda_dir, install_cuda, installed_cuda,
    unpack_cuda,
};
pub use engine::{
    STAMP, engine_dir, engine_program, engine_root, install_engine, installed_engine,
    server_file_name, unpack, wanted_file,
};
pub use image_engine::{
    find_image_engine, image_engine_dir, image_wanted_file, install_image_engine,
    installed_image_engine,
};
pub use parts::{
    CudaRelease, EngineAsset, EngineRelease, Parts, StarterModel, parts, this_platform,
};
pub use runtime::{RUNTIME_URL, missing_runtime, runtime_help};

/// What a setup job is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Engine,
    Unpacking,
    Model,
    /// NVIDIA's CUDA libraries for Audio on the graphics card (task 18.5).
    AudioGpu,
    AudioGpuUnpacking,
}

/// One progress report of a setup job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub stage: Stage,
    pub progress: Progress,
}

impl Step {
    /// The step in plain words, for the progress screen and the command line.
    #[must_use]
    pub fn words(&self) -> String {
        let p = &self.progress;
        let amount = format!(
            "{} of {}",
            size_words(p.bytes_done),
            size_words(p.bytes_total)
        );
        match self.stage {
            Stage::Engine => format!("Downloading the chat engine: {amount}"),
            Stage::Unpacking => "Unpacking the chat engine".to_owned(),
            Stage::Model => format!("Downloading the chat model {}: {amount}", p.file),
            Stage::AudioGpu => {
                format!("Downloading NVIDIA's graphics card libraries for Audio: {amount}")
            }
            Stage::AudioGpuUnpacking => "Unpacking NVIDIA's graphics card libraries".to_owned(),
        }
    }
}

/// Bytes as "1.2 GB" / "340 MB" (decimal units, as download pages show them).
#[must_use]
pub fn size_words(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64;
    if value >= 1e9 {
        format!("{:.1} GB", value / 1e9)
    } else {
        format!("{:.0} MB", value / 1e6)
    }
}

/// Where the engine SlimLLM would start comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineSource {
    /// The engine `slimllm setup` installed.
    Installed,
    /// A path or program name from `[engine] command` that was found.
    Config,
    /// Nothing runnable was found.
    Missing,
}

/// What first-run setup still needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetupStatus {
    pub engine: EngineSource,
    /// The program that would be started, when one was found.
    pub engine_program: Option<PathBuf>,
    /// The pinned release `setup` installs.
    pub engine_release: String,
    /// Bytes still to download for the engine on this computer (0 when installed or when
    /// there is no automatic download for this platform).
    pub engine_download_bytes: u64,
    /// True when this computer has an automatic engine download.
    pub engine_download_available: bool,
    pub models_dir: PathBuf,
    /// Chat models found in the models folder.
    pub models_found: usize,
    /// Visual C++ runtime files Windows lacks; the engine cannot start without them.
    pub runtime_missing: Vec<String>,
    /// NVIDIA's libraries for Audio on the graphics card. Not part of `needs_setup`: Chat
    /// works without them, and Audio can use the CPU.
    pub audio_gpu: AudioGpuStatus,
    /// The engine is missing or no chat model is there.
    pub needs_setup: bool,
}

/// What is installed and what is missing.
#[must_use]
pub fn status(config: &Config, paths: &AppPaths) -> SetupStatus {
    let parts = parts();
    let program = engine_program(&config.engine.command, paths, parts);
    let (engine, engine_program) = if installed_engine(paths, parts).as_deref() == Some(&program) {
        (EngineSource::Installed, Some(program))
    } else if let Some(found) = find_program(&program) {
        (EngineSource::Config, Some(found))
    } else {
        (EngineSource::Missing, None)
    };
    let assets = parts.engine_assets(&this_platform());
    let engine_download_bytes = if engine == EngineSource::Missing {
        assets.iter().map(|a| a.bytes).sum()
    } else {
        0
    };
    let models_found = crate::engine::models::chat_models(paths).len();
    SetupStatus {
        needs_setup: engine == EngineSource::Missing || models_found == 0,
        engine,
        engine_program,
        engine_release: parts.engine.release.clone(),
        engine_download_bytes,
        engine_download_available: !assets.is_empty(),
        runtime_missing: missing_runtime(),
        audio_gpu: audio_gpu_status(paths.install_dir(), parts, &this_platform()),
        models_dir: paths.models_dir().to_path_buf(),
        models_found,
    }
}

/// A program path as written when it exists, else a bare name looked up on PATH (with the
/// Windows program extensions).
#[must_use]
pub fn find_program(program: &Path) -> Option<PathBuf> {
    if program.components().count() > 1 || program.is_absolute() {
        return program.is_file().then(|| program.to_path_buf());
    }
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_owned())
            .split(';')
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let plain = dir.join(program);
        if plain.is_file() {
            return Some(plain);
        }
        extensions.iter().find_map(|ext| {
            let mut name = program.as_os_str().to_os_string();
            name.push(ext);
            let candidate = dir.join(name);
            candidate.is_file().then_some(candidate)
        })
    })
}

/// Downloads a starter model into the models folder (skipped when it is already there with
/// the right hash; a different file of that name is refused, never replaced).
pub async fn download_model(
    paths: &AppPaths,
    model: &StarterModel,
    client: &reqwest::Client,
    cancel: &Cancel,
    progress: &(dyn Fn(Step) + Send + Sync),
) -> Result<PathBuf, DownloadError> {
    let dest = paths.models_dir().join(&model.file);
    let mut files = vec![DownloadFile {
        path: model.file.clone(),
        url: model.url.clone(),
        dest: dest.clone(),
        bytes: model.bytes,
        sha256: model.sha256.to_ascii_lowercase(),
    }];
    if let Some(extra) = &model.mmproj {
        files.push(DownloadFile {
            path: extra.file.clone(),
            url: extra.url.clone(),
            dest: paths.models_dir().join(&extra.file),
            bytes: extra.bytes,
            sha256: extra.sha256.to_ascii_lowercase(),
        });
    }
    let report = |p: Progress| {
        progress(Step {
            stage: Stage::Model,
            progress: p,
        });
    };
    if !dest.exists() {
        let have = std::fs::metadata(download::part_path(&dest)).map_or(0, |m| m.len());
        let needed = model.bytes.saturating_sub(have);
        crate::models::space::enough_space(paths.models_dir(), needed)
            .map_err(|e| DownloadError::Failed(e.to_string()))?;
    }
    download::download(&files, client, None, cancel, download::STALL_LIMIT, &report).await?;
    Ok(dest)
}

/// The HTTP client setup downloads use (redirects followed, as GitHub release files need).
pub fn download_client() -> Result<reqwest::Client, DownloadError> {
    reqwest::Client::builder()
        .user_agent(concat!("slimllm/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| DownloadError::Failed(format!("cannot create the download client: {e}")))
}

/// Memory a Mac can give a model: all of it less what macOS and open apps need (30%, and at
/// least 4 GB).
#[must_use]
pub fn mac_model_mib(total_mib: u64) -> u64 {
    total_mib.saturating_sub((total_mib * 3 / 10).max(4096))
}

/// Total memory of the first NVIDIA card in MiB, from `nvidia-smi` (None without one).
#[must_use]
pub fn gpu_total_mib() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let output = crate::engine::process::run_quiet("/usr/sbin/sysctl", &["-n", "hw.memsize"])?;
        parse_first_number(&String::from_utf8_lossy(&output.stdout))
            .map(|bytes| mac_model_mib(bytes / (1024 * 1024)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let output = crate::engine::process::run_quiet(
            "nvidia-smi",
            &["--query-gpu=memory.total", "--format=csv,noheader,nounits"],
        )?;
        parse_first_number(&String::from_utf8_lossy(&output.stdout))
    }
}

fn parse_first_number(text: &str) -> Option<u64> {
    text.lines().next()?.trim().parse().ok()
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
