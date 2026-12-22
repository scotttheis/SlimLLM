//! The GPU lease file (the design notes §3.2). Audio and Images each take the whole
//! GPU, so while the file names a living process, nothing may start llama-server. The file
//! lives in core because `control::start` and `serve` must refuse; taking and giving back is
//! in `slimllm_core::engine::handoff`.

use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::process;
use crate::paths::AppPaths;
use crate::{Error, Result};

const FORMAT_VERSION: u32 = 1;

/// The tools that can hold the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Audio,
    Images,
}

impl Owner {
    /// The `owner` string stored in the lease file.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Images => "images",
        }
    }

    /// The name shown to the user, which is also the name of its tab.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::Images => "Images",
        }
    }

    /// The command that gives the GPU back.
    #[must_use]
    pub fn release_command(self) -> &'static str {
        match self {
            Self::Audio => "slimllm audio release",
            Self::Images => "slimllm image release",
        }
    }

    /// The owner stored as `text`; `None` for one this version does not know.
    #[must_use]
    #[allow(clippy::should_implement_trait)] // An unknown owner is normal, not an error.
    pub fn from_str(text: &str) -> Option<Self> {
        match text {
            "audio" => Some(Self::Audio),
            "images" => Some(Self::Images),
            _ => None,
        }
    }
}

/// Contents of `<data dir>/gpu_lease.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub format_version: u32,
    /// [`Owner::as_str`]; a newer SlimLLM may store one this version does not know.
    pub owner: String,
    pub pid: u32,
    /// Program name of `pid`, so a pid the OS reused is not mistaken for the owner.
    #[serde(default)]
    pub pid_name: Option<String>,
    pub model: String,
    /// llama-server was running when the owner took the GPU, so giving it back starts it again.
    #[serde(default)]
    pub restart_engine: bool,
    /// Seconds since the Unix epoch.
    pub since: u64,
    /// The process the owner started to use the GPU (the image engine). If the owner dies
    /// without stopping it, the next check of the stale lease does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_pid: Option<u32>,
    /// Program name of `child_pid` as [`process::process_name`] reports it. Without it the
    /// child is never killed: the pid may belong to another program by now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_name: Option<String>,
}

impl Lease {
    /// An Audio lease for the current process.
    #[must_use]
    pub fn for_this_process(model: &str) -> Self {
        Self::new(Owner::Audio, model)
    }

    /// A lease of `owner` for the current process, without a child process.
    #[must_use]
    pub fn new(owner: Owner, model: &str) -> Self {
        let pid = std::process::id();
        Self {
            format_version: FORMAT_VERSION,
            owner: owner.as_str().to_string(),
            pid,
            pid_name: process::process_name(pid),
            model: model.to_string(),
            restart_engine: false,
            since: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            child_pid: None,
            child_name: None,
        }
    }

    /// The owner's name for messages.
    #[must_use]
    pub fn owner_name(&self) -> &'static str {
        Owner::from_str(&self.owner).map_or("another SlimLLM tool", Owner::name)
    }
}

#[must_use]
pub fn lease_file(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("gpu_lease.json")
}

/// Writes the lease atomically (temp file, then rename).
pub fn write_lease(paths: &AppPaths, lease: &Lease) -> Result<()> {
    let _guard = acquire_lease_lock(paths)?;
    write_lease_locked(paths, lease)
}

fn write_lease_locked(paths: &AppPaths, lease: &Lease) -> Result<()> {
    let path = lease_file(paths);
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(lease)
        .map_err(|error| Error::Message(format!("cannot encode the GPU lease: {error}")))?;
    fs::write(&tmp, text)
        .and_then(|()| fs::rename(&tmp, &path))
        .map_err(|error| Error::Message(format!("cannot write '{}': {error}", path.display())))
}

/// Writes the lease only if no lease file exists, so two processes taking the GPU at once
/// cannot both win. The file appears complete (temp file, then a hard link), never half
/// written; a reader would treat a half-written file as stale and remove it.
pub fn claim_lease(paths: &AppPaths, lease: &Lease) -> Result<()> {
    let _guard = acquire_lease_lock(paths)?;
    if let LeaseCheck::Held(held) =
        check_lease_locked(paths, &|pid, name| process::is_running_as(pid, name))
    {
        return Err(Error::Message(refusal_message(&held)));
    }
    let path = lease_file(paths);
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let text = serde_json::to_string_pretty(lease)
        .map_err(|error| Error::Message(format!("cannot encode the GPU lease: {error}")))?;
    let write_error = |error: std::io::Error| {
        Error::Message(format!("cannot write '{}': {error}", path.display()))
    };
    fs::write(&tmp, text).map_err(write_error)?;
    let linked = fs::hard_link(&tmp, &path);
    let result = match linked {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(claim_conflict_error(paths))
        }
        // A file system without hard links: other SlimLLM processes hold the same lock, so
        // only an external or older writer can race this final existence check.
        Err(_) if path.exists() => Err(claim_conflict_error(paths)),
        Err(_) => fs::rename(&tmp, &path).map_err(write_error),
    };
    super::state::remove_file_if_present(&tmp);
    result
}

fn claim_conflict_error(paths: &AppPaths) -> Error {
    match check_lease_locked(paths, &|pid, name| process::is_running_as(pid, name)) {
        LeaseCheck::Held(held) => Error::Message(refusal_message(&held)),
        LeaseCheck::Free | LeaseCheck::Stale(_) | LeaseCheck::Unavailable => {
            Error::Message("another program took the GPU at the same moment; try again".into())
        }
    }
}

pub fn remove_lease(paths: &AppPaths) {
    match acquire_lease_lock(paths) {
        Ok(_guard) => remove_lease_locked(paths),
        Err(error) => tracing::error!(%error, "could not lock the GPU lease for removal"),
    }
}

fn remove_lease_locked(paths: &AppPaths) {
    super::state::remove_file_if_present(&lease_file(paths));
}

/// The lock file is persistent so every process locks the same file, even when the lease
/// itself is removed and recreated. The OS releases the lock automatically if a process exits.
fn acquire_lease_lock(paths: &AppPaths) -> Result<File> {
    let path = lease_file(paths).with_file_name("gpu_lease.lock");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            Error::Message(format!("cannot create '{}': {error}", parent.display()))
        })?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| Error::Message(format!("cannot open '{}': {error}", path.display())))?;
    file.lock()
        .map_err(|error| Error::Message(format!("cannot lock '{}': {error}", path.display())))?;
    Ok(file)
}

/// What the lease file says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseCheck {
    /// No file.
    Free,
    /// The owner is running.
    Held(Lease),
    /// The owner is gone: the file is already removed. The old lease says whether the chat
    /// engine was running before the owner took the GPU.
    Stale(Option<Lease>),
    /// The lease could not be checked safely, so GPU operations must stop.
    Unavailable,
}

/// The lease if its owner is still running. A lease whose process is gone (or unreadable)
/// is stale: it is removed and logged, and `None` is returned.
#[must_use]
pub fn read_lease(paths: &AppPaths) -> Option<Lease> {
    match check_lease(paths) {
        LeaseCheck::Held(lease) => Some(lease),
        LeaseCheck::Unavailable => Some(unavailable_lease()),
        LeaseCheck::Free | LeaseCheck::Stale(_) => None,
    }
}

#[must_use]
pub fn check_lease(paths: &AppPaths) -> LeaseCheck {
    check_lease_with(paths, &|pid, name| process::is_running_as(pid, name))
}

/// [`check_lease`] with the liveness check of the owner supplied (tests use a fake).
pub fn check_lease_with(paths: &AppPaths, alive: &dyn Fn(u32, Option<&str>) -> bool) -> LeaseCheck {
    let _guard = match acquire_lease_lock(paths) {
        Ok(guard) => guard,
        Err(error) => {
            tracing::error!(%error, "could not check the GPU lease; refusing GPU access");
            return LeaseCheck::Unavailable;
        }
    };
    check_lease_locked(paths, alive)
}

fn check_lease_locked(paths: &AppPaths, alive: &dyn Fn(u32, Option<&str>) -> bool) -> LeaseCheck {
    let text = match fs::read_to_string(lease_file(paths)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return LeaseCheck::Free,
        Err(error) => {
            tracing::error!(%error, "could not read the GPU lease; refusing GPU access");
            return LeaseCheck::Unavailable;
        }
    };
    match serde_json::from_str::<Lease>(&text) {
        Ok(lease) if alive(lease.pid, lease.pid_name.as_deref()) => LeaseCheck::Held(lease),
        Ok(lease) => {
            tracing::warn!(
                pid = lease.pid,
                "removed a stale GPU lease: its owner is gone"
            );
            kill_orphan(&lease);
            remove_lease_locked(paths);
            LeaseCheck::Stale(Some(lease))
        }
        Err(error) => {
            tracing::warn!(%error, "removed an unreadable GPU lease");
            remove_lease_locked(paths);
            LeaseCheck::Stale(None)
        }
    }
}

fn unavailable_lease() -> Lease {
    Lease {
        format_version: FORMAT_VERSION,
        owner: "unavailable".to_string(),
        pid: 0,
        pid_name: None,
        model: "GPU lease could not be checked".to_string(),
        restart_engine: false,
        since: 0,
        child_pid: None,
        child_name: None,
    }
}

/// Kills the child process a dead owner left behind, if it still runs under its own name.
fn kill_orphan(lease: &Lease) {
    let (Some(pid), Some(name)) = (lease.child_pid, lease.child_name.as_deref()) else {
        return;
    };
    if process::is_running_as(pid, Some(name)) {
        tracing::warn!(
            pid,
            name,
            "killing the process a dead GPU owner left behind"
        );
        let _ = process::force_kill_tree(pid);
    }
}

/// [`read_lease`] with the liveness check supplied (tests use a fake).
pub fn read_lease_with(
    paths: &AppPaths,
    alive: &dyn Fn(u32, Option<&str>) -> bool,
) -> Option<Lease> {
    match check_lease_with(paths, alive) {
        LeaseCheck::Held(lease) => Some(lease),
        LeaseCheck::Unavailable => Some(unavailable_lease()),
        LeaseCheck::Free | LeaseCheck::Stale(_) => None,
    }
}

/// The text shown when something tries to take the GPU while a tool holds it.
#[must_use]
pub fn refusal_message(lease: &Lease) -> String {
    if lease.owner == "unavailable" {
        return "Cannot safely check the GPU lease; check access to the SlimLLM data folder."
            .into();
    }
    let release = match Owner::from_str(&lease.owner) {
        Some(owner) => format!(
            "Release it in the {} tab or run `{}`.",
            owner.name(),
            owner.release_command()
        ),
        None => "Release it in that tool.".to_string(),
    };
    format!(
        "GPU held by {} (pid {}, model {}). {release}",
        lease.owner_name(),
        lease.pid,
        lease.model
    )
}

/// `Err` with [`refusal_message`] while a living owner holds the lease.
pub fn ensure_free(paths: &AppPaths) -> Result<()> {
    match check_lease(paths) {
        LeaseCheck::Held(lease) => Err(Error::Message(refusal_message(&lease))),
        LeaseCheck::Unavailable => Err(Error::Message(
            "cannot check the GPU lease; refusing to start the engine".into(),
        )),
        LeaseCheck::Free | LeaseCheck::Stale(_) => Ok(()),
    }
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
