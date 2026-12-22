//! The exact command line and environment for `sd-server` (the image design notes,
//! "Process start"). Pure: nothing here starts a process.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::bundle::ImageBundle;
use crate::error::{ImageError, Result};
use crate::plan::Plan;

/// Everything needed to start the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env_path: OsString,
    pub run_dir: PathBuf,
    pub key_file: PathBuf,
    pub port: u16,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Builds the launch: arguments in the design's order, memory flags last. `env_path` is the
/// CUDA folder (if any), then `exe_dir`, then the old `PATH`.
#[must_use]
#[allow(clippy::too_many_arguments)] // the card fixes this signature
pub fn build_launch(
    engine: &Path,
    bundle: &ImageBundle,
    plan: &Plan,
    run_dir: &Path,
    port: u16,
    cuda_dir: Option<&Path>,
    exe_dir: &Path,
    old_path: &OsStr,
) -> Launch {
    let key_file = run_dir.join("key.txt");
    let mut args: Vec<String> = vec![
        "--listen-ip".into(),
        "127.0.0.1".into(),
        "--listen-port".into(),
        port.to_string(),
        "--api-key-file".into(),
        text(&key_file),
        "--output-dir".into(),
        text(run_dir),
        "--serve-html-path".into(),
        text(&run_dir.join("blank.txt")),
        "--no-media-view".into(),
        "--log-level".into(),
        "info".into(),
        "--max-pending-jobs".into(),
        "1".into(),
        "--completed-ttl-seconds".into(),
        "60".into(),
        "--diffusion-model".into(),
        text(&bundle.diffusion_model),
        "--vae".into(),
        text(&bundle.vae),
        "--llm".into(),
        text(&bundle.llm),
    ];
    if let Some(vision) = &bundle.llm_vision {
        args.push("--llm_vision".into());
        args.push(text(vision));
    }
    args.push("--lora-model-dir".into());
    args.push(text(&bundle.lora_dir));
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    args.push("--vae-tiling".into());
    args.extend(plan.flags());

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(cuda) = cuda_dir {
        dirs.push(cuda.to_path_buf());
    }
    dirs.push(exe_dir.to_path_buf());
    dirs.extend(std::env::split_paths(old_path));
    // join_paths fails only when an entry holds the separator; fall back to the old PATH.
    let env_path = std::env::join_paths(dirs).unwrap_or_else(|_| old_path.to_os_string());

    Launch {
        program: engine.to_path_buf(),
        args,
        env_path,
        run_dir: run_dir.to_path_buf(),
        key_file,
        port,
    }
}

/// Creates `run_dir` empty (it is scratch, emptied at every engine start) with `blank.txt`.
/// Refuses any folder not named `engine-run`.
pub fn prepare_run_dir(run_dir: &Path) -> Result<()> {
    if run_dir.file_name() != Some(OsStr::new("engine-run")) {
        return Err(ImageError::Store(format!(
            "refusing to clear '{}': not an engine-run folder",
            run_dir.display()
        )));
    }
    std::fs::create_dir_all(run_dir)?;
    for entry in std::fs::read_dir(run_dir)? {
        let path = entry?.path();
        if path.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    std::fs::write(run_dir.join("blank.txt"), "SlimLLM image engine")?;
    Ok(())
}

/// A new key: 32 random bytes as 64 hex characters.
#[must_use]
pub fn new_key() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes[..]);
    hex::encode(bytes)
}

/// Writes the key where only this user can read it.
pub fn write_key(path: &Path, key: &str) -> Result<()> {
    slimllm_core::keys::write_private_file(path, key)?;
    Ok(())
}

/// A free local port: bind `127.0.0.1:0`, read the port, close.
pub fn free_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}
