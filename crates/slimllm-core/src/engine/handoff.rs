//! Taking the GPU from Chat for Audio or Images and giving it back (the design notes
//! §3.2, the image design notes). The lease file itself is in [`super::lease`].
//! Everything that touches the outside world sits behind small traits so the steps are
//! tested with fakes; `SlimHost` and `NvidiaSmi` are the real ones.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use super::lease::{self, Lease, Owner};
use super::{RouterClient, control, first_api_key, process};
use crate::config::Config;
use crate::paths::AppPaths;
use crate::{Error, Result};

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long VRAM gets to fall after the engine is dropped, and how often it is checked.
pub const VRAM_WAIT: Duration = Duration::from_secs(10);
pub const VRAM_POLL: Duration = Duration::from_millis(500);
/// Allow the CUDA driver context to remain while the GUI is open. Real 9.17 runs
/// retained 297-313 MiB after synchronized model frees; model weights were gone.
pub const VRAM_SLACK_MB: u32 = 384;
/// How long a killed image engine gets to disappear.
const CHILD_WAIT: Duration = Duration::from_secs(10);

/// Used GPU memory in MiB (`nvidia-smi`); `None` when it cannot be read.
pub trait GpuProbe: Send + Sync {
    fn used_mb(&self) -> Option<u32>;
}

/// Sleeping, so tests do not wait for real seconds.
pub trait Clock: Send + Sync {
    fn sleep(&self, duration: Duration) -> BoxFut<'_, ()>;
}

/// What the lease needs from the chat side: the router and its background server.
pub trait EngineHost: Send + Sync {
    /// Router models that are not unloaded (empty when the server is not running).
    fn loaded_models(&self) -> BoxFut<'_, Result<Vec<String>>>;
    fn unload(&self, model: &str) -> BoxFut<'_, Result<()>>;
    /// Stops the background server; true if it was running.
    fn stop_engine(&self) -> BoxFut<'_, Result<bool>>;
    fn start_engine(&self) -> BoxFut<'_, Result<()>>;
}

/// The GPU while a tool holds it. Give it back with [`give_back`].
#[derive(Clone, Debug)]
pub struct TakenGpu {
    pub lease: Lease,
    /// Chat models that were loaded; Chat offers "Reload" for them (they are not reloaded
    /// automatically).
    pub previous_models: Vec<String>,
    pub engine_was_running: bool,
    /// VRAM before anything was unloaded, and once the engine was stopped.
    pub vram_before_mb: Option<u32>,
    pub vram_free_mb: Option<u32>,
}

/// Writes the lease, then unloads every router model and stops the engine. The lease comes
/// first so nothing (the GUI's profile switch, `slimllm start`, an MCP host) can start the
/// engine between the stop and the write. If a step fails, the lease is removed again and
/// a stopped engine is restarted, so Chat is never left without both. The caller loads its
/// engine on CUDA afterwards and shows `vram_before_mb`/`vram_free_mb` in the right bar.
pub async fn take_gpu(
    host: &dyn EngineHost,
    probe: &dyn GpuProbe,
    paths: &AppPaths,
    owner: Owner,
    model: &str,
) -> Result<TakenGpu> {
    if let Some(held) = lease::read_lease(paths) {
        return Err(Error::Message(lease::refusal_message(&held)));
    }
    let mut lease = Lease::new(owner, model);
    lease::claim_lease(paths, &lease)?;
    let vram_before_mb = probe.used_mb();
    let (previous_models, engine_was_running) = match empty_router(host).await {
        Ok(done) => done,
        Err(error) => {
            lease::remove_lease(paths);
            return Err(error);
        }
    };
    if engine_was_running {
        lease.restart_engine = true;
        if let Err(error) = lease::write_lease(paths, &lease) {
            lease::remove_lease(paths);
            if let Err(start) = host.start_engine().await {
                tracing::warn!(%start, "could not restart the engine after a failed take");
            }
            return Err(error);
        }
    }
    Ok(TakenGpu {
        lease,
        previous_models,
        engine_was_running,
        vram_before_mb,
        vram_free_mb: probe.used_mb(),
    })
}

/// Unloads every router model, then stops the engine (true if it was running).
async fn empty_router(host: &dyn EngineHost) -> Result<(Vec<String>, bool)> {
    let previous_models = host.loaded_models().await?;
    for loaded in &previous_models {
        host.unload(loaded).await?;
    }
    Ok((previous_models, host.stop_engine().await?))
}

/// Records the image engine this process started in its own Images lease (Audio has no
/// child process), so the engine can be killed if this program dies or is released by force.
/// `name` is the program's name as [`process::program_name`] gives it. Fails, changing
/// nothing, if the GPU is no longer held by Images in this process.
pub fn set_child(paths: &AppPaths, pid: u32, name: &str) -> Result<()> {
    match lease::read_lease(paths) {
        Some(mut ours) if is_owned_by(&ours, Owner::Images) && ours.pid == std::process::id() => {
            ours.child_pid = Some(pid);
            ours.child_name = Some(name.to_string());
            lease::write_lease(paths, &ours)
        }
        Some(other) => Err(Error::Message(lease::refusal_message(&other))),
        None => Err(Error::Message("Images no longer holds the GPU".into())),
    }
}

fn is_owned_by(lease: &Lease, owner: Owner) -> bool {
    Owner::from_str(&lease.owner) == Some(owner)
}

#[derive(Clone, Debug)]
pub struct GiveBackReport {
    pub vram_after_mb: Option<u32>,
    pub waited: Duration,
    pub engine_restarted: bool,
    pub previous_models: Vec<String>,
}

/// Gives the GPU back. The caller has already dropped its engine (and finished or paused
/// its generation). Waits up to [`VRAM_WAIT`] for VRAM to fall, deletes the lease, and
/// starts the engine again if it was running. A VRAM that stays high is logged, not fatal.
pub async fn give_back(
    taken: TakenGpu,
    host: &dyn EngineHost,
    probe: &dyn GpuProbe,
    clock: &dyn Clock,
    paths: &AppPaths,
) -> Result<GiveBackReport> {
    let target = taken.vram_free_mb.map(|free| free + VRAM_SLACK_MB);
    let mut waited = Duration::ZERO;
    let mut vram_after_mb = probe.used_mb();
    while let (Some(target), Some(now)) = (target, vram_after_mb) {
        if now <= target {
            break;
        }
        if waited >= VRAM_WAIT {
            tracing::warn!(now, target, "VRAM did not fall within the wait; going on");
            break;
        }
        clock.sleep(VRAM_POLL).await;
        waited += VRAM_POLL;
        vram_after_mb = probe.used_mb();
    }
    // After a forced release another tool may hold the GPU by now: its lease is not ours to
    // remove, and Chat's engine must stay off.
    let taken_over = lease::read_lease(paths)
        .is_some_and(|now| now.pid != taken.lease.pid || now.owner != taken.lease.owner);
    let restart = taken.engine_was_running && !taken_over;
    if !taken_over {
        lease::remove_lease(paths);
    }
    if restart {
        host.start_engine().await?;
    }
    Ok(GiveBackReport {
        vram_after_mb,
        waited,
        engine_restarted: restart,
        previous_models: taken.previous_models,
    })
}

#[derive(Clone, Debug)]
pub enum ReleaseOutcome {
    NotHeld,
    OwnerRunning(Lease),
    /// Another tool holds the GPU: nothing was released, not even with `force`.
    /// [`lease::refusal_message`] names the command that releases it.
    HeldByOther(Lease),
    Released {
        lease: Lease,
        engine_restarted: bool,
    },
}

/// Releases the GPU for `owner`, possibly from another process (`slimllm audio release`):
/// the lease file names a pid in this or another program. A living foreign owner is only
/// released with `force`, which also kills the image engine it started. A lease left by a
/// dead process is cleaned up whichever tool wrote it.
pub async fn release(
    host: &dyn EngineHost,
    paths: &AppPaths,
    owner: Owner,
    force: bool,
) -> Result<ReleaseOutcome> {
    let held = match lease::check_lease(paths) {
        lease::LeaseCheck::Free | lease::LeaseCheck::Stale(None) => {
            return Ok(ReleaseOutcome::NotHeld);
        }
        // The owner crashed: the file is already gone, but the chat engine may need a start.
        lease::LeaseCheck::Stale(Some(old)) => {
            if old.restart_engine {
                host.start_engine().await?;
            }
            return Ok(ReleaseOutcome::Released {
                engine_restarted: old.restart_engine,
                lease: old,
            });
        }
        lease::LeaseCheck::Held(held) => held,
        lease::LeaseCheck::Unavailable => {
            return Err(Error::Message(
                "cannot check the GPU lease; refusing to release it".into(),
            ));
        }
    };
    if !is_owned_by(&held, owner) {
        return Ok(ReleaseOutcome::HeldByOther(held));
    }
    if held.pid != std::process::id() && !force {
        return Ok(ReleaseOutcome::OwnerRunning(held));
    }
    if force {
        kill_child(&held).await;
    }
    lease::remove_lease(paths);
    if held.restart_engine {
        host.start_engine().await?;
    }
    Ok(ReleaseOutcome::Released {
        engine_restarted: held.restart_engine,
        lease: held,
    })
}

/// Kills the process the owner started on the GPU, if it still runs under its own name, and
/// waits for it to be gone. Without a recorded name nothing is killed: the pid may belong to
/// another program by now.
pub(super) async fn kill_child(lease: &Lease) {
    let (Some(pid), Some(name)) = (lease.child_pid, lease.child_name.as_deref()) else {
        return;
    };
    if !process::is_running_as(pid, Some(name)) {
        return;
    }
    tracing::warn!(
        pid,
        name,
        "killing the GPU process of a lease released by force"
    );
    let tree = process::force_kill_tree(pid);
    if !process::wait_gone(&tree, CHILD_WAIT).await {
        tracing::warn!(
            pid,
            name,
            "the killed GPU process has not ended yet; going on"
        );
    }
}

// ---- the real implementations ----

pub struct NvidiaSmi;

impl GpuProbe for NvidiaSmi {
    fn used_mb(&self) -> Option<u32> {
        let mut command = std::process::Command::new("nvidia-smi");
        command.args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]);
        process::hide_std(&mut command);
        let output = command.output().ok()?;
        parse_used_mb(&String::from_utf8_lossy(&output.stdout))
    }
}

/// First GPU's line of `nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits`.
#[must_use]
pub fn parse_used_mb(text: &str) -> Option<u32> {
    text.lines().next()?.trim().parse().ok()
}

pub struct TokioClock;

impl Clock for TokioClock {
    fn sleep(&self, duration: Duration) -> BoxFut<'_, ()> {
        Box::pin(tokio::time::sleep(duration))
    }
}

/// The real chat side: slimllm's background server.
pub struct SlimHost {
    pub config: Config,
    pub config_path: Option<PathBuf>,
    pub paths: AppPaths,
    /// The slimllm program (`serve` is started from it).
    pub exe: PathBuf,
}

impl SlimHost {
    /// The engine at `base`, or where the settings put it.
    fn router(&self, base: Option<String>) -> Result<RouterClient> {
        let own = || format!("http://127.0.0.1:{}", self.config.engine.port);
        RouterClient::new(base.unwrap_or_else(own), first_api_key(&self.paths))
    }
}

impl EngineHost for SlimHost {
    fn loaded_models(&self) -> BoxFut<'_, Result<Vec<String>>> {
        Box::pin(async move {
            let status = control::status(&self.paths).await?;
            if status.running {
                return Ok(status.active_models.into_iter().map(|m| m.id).collect());
            }
            // The record of the engine can be lost while the engine lives on; then it is
            // asked itself. No answer means there is none.
            let mut models = self.router(None)?.models().await.unwrap_or_default();
            models.retain(|m| m.status.as_deref().is_some_and(|s| s != "unloaded"));
            Ok(models.into_iter().map(|m| m.id).collect())
        })
    }

    fn unload(&self, model: &str) -> BoxFut<'_, Result<()>> {
        let model = model.to_string();
        Box::pin(async move {
            let status = control::status(&self.paths).await?;
            let base = status.api_url;
            let base = base.map(|api| api.trim_end_matches("/v1").to_owned());
            self.router(base)?.unload(&model).await
        })
    }

    fn stop_engine(&self) -> BoxFut<'_, Result<bool>> {
        Box::pin(async move { Ok(control::stop(&self.paths).await?.was_running) })
    }

    fn start_engine(&self) -> BoxFut<'_, Result<()>> {
        Box::pin(async move {
            control::start(
                &self.config,
                self.config_path.as_deref(),
                &self.paths,
                &self.exe,
            )
            .await?;
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
