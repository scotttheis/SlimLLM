//! Audio-specific checks for `slimllm doctor`.

use std::fs;
use std::io;
use std::path::Path;

use slimllm_audio::manifest::{FileSpec, Manifest, ModelSpec};
use slimllm_core::engine::lease::{LeaseCheck, Owner, check_lease};
use slimllm_core::models::places::Places;
use slimllm_core::paths::AppPaths;

use crate::Ctx;

use super::{Level, Report, program_output};

#[path = "doctor_audio_files.rs"]
mod files;
use files::converted_folder_line;

#[derive(Clone)]
struct AudioLine {
    level: Level,
    what: String,
    detail: String,
    fix: String,
}

impl AudioLine {
    fn new(
        level: Level,
        what: impl Into<String>,
        detail: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            level,
            what: what.into(),
            detail: detail.into(),
            fix: fix.into(),
        }
    }

    fn print(&self, report: &mut Report) {
        report.line(self.level, &self.what, &self.detail, &self.fix);
    }
}

pub(super) async fn check(ctx: &Ctx, report: &mut Report, gpu_visible: bool, quick: bool) {
    if !ctx.config.audio.enabled {
        report.line(Level::Ok, "audio", "off ([audio] enabled = false)", "");
        return;
    }

    let manifest = Manifest::built_in().map_err(|error| error.to_string());
    check_enabled(ctx, report, gpu_visible, manifest, quick).await;
}

async fn check_enabled(
    ctx: &Ctx,
    report: &mut Report,
    gpu_visible: bool,
    manifest: Result<Manifest, String>,
    quick: bool,
) {
    let models_dir = ctx.config.audio.resolve_models_dir(ctx.paths.install_dir());
    // Audio nobody has set up yet is not a problem: one line, no failures (task 18.4).
    let unused = ctx.config.audio.models_dir.is_none() && !models_dir.exists();
    if unused {
        report.line(
            Level::Ok,
            "audio models",
            "none yet (optional); the app's Audio tool downloads them",
            "",
        );
    } else {
        models_dir_line(&models_dir).print(report);
    }

    match manifest {
        Ok(_) if unused => {}
        Ok(manifest) => {
            let places = Places::load(ctx.paths.data_dir());
            for line in model_lines_placed(&manifest, &models_dir, &places, !quick) {
                line.print(report);
            }
        }
        Err(error) => report.line(
            Level::Fail,
            "audio models",
            &format!("cannot read the built-in model manifest: {error}"),
            "repair crates/slimllm-audio/audio_models.toml and rebuild",
        ),
    }

    let ffmpeg = if ctx.config.audio.ffmpeg.is_empty() {
        "ffmpeg"
    } else {
        ctx.config.audio.ffmpeg.as_str()
    };
    ffmpeg_line(ffmpeg).await.print(report);

    for line in gpu_lines(gpu_visible) {
        line.print(report);
    }
    lease_line(&ctx.paths).print(report);
    if let Some(line) = converted_folder_line(&models_dir) {
        line.print(report);
    }
}

fn models_dir_line(models_dir: &Path) -> AudioLine {
    if models_dir.is_dir() {
        AudioLine::new(
            Level::Ok,
            "audio models folder",
            format!("{} exists", models_dir.display()),
            "",
        )
    } else {
        AudioLine::new(
            Level::Fail,
            "audio models folder",
            format!("{} does not exist", models_dir.display()),
            "set [audio] models_dir to the folder that holds Kokoro-82M (see docs/AUDIO.md)",
        )
    }
}

/// `hash`: also compare each file's SHA-256 (slow on large models); otherwise size only.
#[cfg(test)]
fn model_lines(manifest: &Manifest, models_dir: &Path, hash: bool) -> Vec<AudioLine> {
    model_lines_placed(manifest, models_dir, &Places::default(), hash)
}

fn model_lines_placed(
    manifest: &Manifest,
    models_dir: &Path,
    places: &Places,
    hash: bool,
) -> Vec<AudioLine> {
    let mut lines = Vec::new();
    for model in &manifest.models {
        lines.extend(model_lines_for(model, models_dir, places, hash));
    }
    lines
}

fn model_lines_for(
    model: &ModelSpec,
    models_dir: &Path,
    places: &Places,
    hash: bool,
) -> Vec<AudioLine> {
    let what = format!("audio model '{}'", model.name);
    // Download-only entries have no expected hashes yet, so a folder cannot be verified.
    if model.files.is_empty() {
        if model.default {
            return vec![AudioLine::new(
                Level::Fail,
                what,
                "the default model has no files to verify",
                format!("install {} model files (see docs/AUDIO.md)", model.name),
            )];
        }
        return vec![AudioLine::new(
            Level::Ok,
            what,
            "not installed (optional)",
            "",
        )];
    }

    let model_dir = slimllm_audio::model_files::model_dir(model, models_dir, places);
    if !model_dir.is_dir() {
        if model.default {
            return vec![AudioLine::new(
                Level::Fail,
                what,
                format!("not installed under {}", models_dir.display()),
                format!(
                    "install {} under [audio] models_dir (see docs/AUDIO.md)",
                    model.name
                ),
            )];
        }
        return vec![AudioLine::new(
            Level::Ok,
            what,
            "not installed (optional)",
            "",
        )];
    }

    let mut checked = 0usize;
    let mut failures = 0usize;
    let mut lines = Vec::new();
    for file in &model.files {
        let path = model_dir.join(&file.path);
        // Conversion source files are optional here; validate them only when present.
        if file.convert && !path.exists() {
            continue;
        }
        checked += 1;
        if let Err(detail) = check_file(&path, file, hash) {
            failures += 1;
            lines.push(AudioLine::new(
                Level::Fail,
                format!("{what} file '{}'", file.path),
                detail,
                "restore the file from the model source listed in THIRD_PARTY_MODELS.md (see docs/AUDIO.md)",
            ));
        }
    }

    if failures == 0 {
        lines.push(AudioLine::new(
            Level::Ok,
            what,
            if hash {
                format!("installed; {checked} file(s) match size and SHA-256")
            } else {
                format!(
                    "installed; {checked} file(s) match size (SHA-256 not checked: quick check)"
                )
            },
            "",
        ));
    } else {
        lines.push(AudioLine::new(
            Level::Fail,
            what,
            format!("installed; {failures} file(s) failed size or SHA-256 checks"),
            "restore the model files from the source listed in THIRD_PARTY_MODELS.md (see docs/AUDIO.md)",
        ));
    }
    lines
}

fn check_file(path: &Path, spec: &FileSpec, hash: bool) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "file is missing".to_owned()
        } else {
            format!("cannot read file metadata: {error}")
        }
    })?;
    if !metadata.is_file() {
        return Err("path is not a regular file".into());
    }
    if metadata.len() != spec.bytes {
        return Err(format!(
            "wrong size: {} bytes; expected {}",
            metadata.len(),
            spec.bytes
        ));
    }
    if !hash {
        return Ok(());
    }
    let actual = slimllm_audio::sha256_file(path)
        .map_err(|error| format!("cannot read file for SHA-256: {error}"))?;
    if actual != spec.sha256 {
        return Err("SHA-256 does not match the manifest".into());
    }
    Ok(())
}

async fn ffmpeg_line(program: &str) -> AudioLine {
    match program_output(program, &["-version"]).await {
        Ok(output) => {
            let version = output
                .lines()
                .find(|line| !line.trim().is_empty())
                .map(str::trim);
            let detail = match version {
                Some(version) => format!("{program} runs ({version})"),
                None => format!("{program} runs"),
            };
            AudioLine::new(Level::Ok, "ffmpeg", detail, "")
        }
        Err(error) => AudioLine::new(
            Level::Warn,
            "ffmpeg",
            format!(
                "cannot run {program} -version: {error}; Audio still works, only MP3/M4B export is unavailable"
            ),
            "install ffmpeg or set [audio] ffmpeg to its full path",
        ),
    }
}

fn gpu_lines(gpu_visible: bool) -> Vec<AudioLine> {
    let mut lines = Vec::with_capacity(3);
    if gpu_visible {
        lines.push(AudioLine::new(
            Level::Ok,
            "audio GPU",
            "NVIDIA GPU visible",
            "",
        ));
        lines.push(AudioLine::new(
            Level::Ok,
            "audio CUDA",
            "this build includes CUDA speech engines",
            "",
        ));
    } else {
        lines.push(AudioLine::new(
            Level::Warn,
            "audio GPU",
            "Audio will run on the CPU (slow)",
            "install the NVIDIA driver or set [audio] device = \"cpu\" to use CPU mode",
        ));
        lines.push(AudioLine::new(
            Level::Ok,
            "audio CUDA",
            "this build includes CUDA speech engines, but no NVIDIA GPU is visible",
            "",
        ));
    }
    lines
}

fn lease_line(paths: &AppPaths) -> AudioLine {
    match check_lease(paths) {
        LeaseCheck::Free => AudioLine::new(Level::Ok, "GPU lease", "free", ""),
        LeaseCheck::Held(lease) => AudioLine::new(
            Level::Warn,
            "GPU lease",
            format!(
                "held by {owner} (model {}, pid {}{}); Chat is paused, and API clients pause while {owner} holds the GPU",
                lease.model,
                lease.pid,
                lease
                    .child_pid
                    .map_or_else(String::new, |pid| format!(", engine pid {pid}")),
                owner = lease.owner_name(),
            ),
            format!(
                "{} --force from another terminal if the owner is stuck",
                Owner::from_str(&lease.owner)
                    .map_or("slimllm audio release", Owner::release_command)
            ),
        ),
        LeaseCheck::Stale(Some(lease)) => AudioLine::new(
            Level::Warn,
            "GPU lease",
            format!(
                "stale lease (model {}, pid {}): owner is gone and the lease file was removed",
                lease.model, lease.pid
            ),
            // The file is gone, so only a plain start brings a stopped engine back.
            if lease.restart_engine {
                "slimllm start"
            } else {
                ""
            },
        ),
        LeaseCheck::Stale(None) => AudioLine::new(
            Level::Warn,
            "GPU lease",
            "unreadable stale lease was removed",
            "",
        ),
        LeaseCheck::Unavailable => AudioLine::new(
            Level::Fail,
            "GPU lease",
            "could not check the GPU lease; GPU operations are blocked",
            "check access to the SlimLLM data folder",
        ),
    }
}

#[cfg(test)]
#[path = "doctor_audio_tests.rs"]
mod tests;
