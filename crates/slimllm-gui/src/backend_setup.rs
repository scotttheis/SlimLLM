//! First-run setup work for the window (task 18.1): reading what is installed and running the
//! download of the engine, with `slimllm_core::setup`. When a download
//! finishes, the engine is started and the model list read again. Models are not fetched here:
//! the Chat card downloads them (task 18.19).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use slimllm_core::config::Config;
use slimllm_core::download::{Cancel, DownloadError};
use slimllm_core::paths::AppPaths;
use slimllm_core::setup::{self, EngineSource, Step};

use crate::backend::Backend;
use crate::setup_ui::{SetupAction, SetupReply};
use crate::state::{GuiState, Reply};

/// The window's setup work: how to read the config, and the running download's Cancel.
#[derive(Default)]
pub struct SetupWork {
    pub loader: Option<SetupLoader>,
    pub cancel: Option<Cancel>,
}

/// Loads the current config and folders (the config file can change while the app runs, for
/// example a new models folder).
pub type SetupLoader = Arc<dyn Fn() -> Result<(Config, AppPaths), String> + Send + Sync>;

impl Backend {
    pub(crate) fn setup_action(&mut self, state: &mut GuiState, action: SetupAction) {
        match action {
            SetupAction::Check => self.setup_check(),
            SetupAction::Start => {
                state.setup.started();
                self.setup_start(state, Job::Chat);
            }
            SetupAction::AudioGpu => {
                state.setup.started_audio_gpu();
                self.setup_start(state, Job::AudioGpu);
            }
            SetupAction::Images { engine, cuda } => {
                state.setup.started_image();
                self.setup_start(state, Job::Images { engine, cuda });
            }
            SetupAction::Cancel => {
                if let Some(cancel) = &self.setup.cancel {
                    cancel.cancel();
                }
            }
        }
    }

    pub(crate) fn setup_check(&self) {
        let Some(loader) = self.setup.loader.clone() else {
            return;
        };
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let Ok((config, paths)) = loader() else {
                return;
            };
            let status = setup::status(&config, &paths);
            let vram = setup::gpu_total_mib();
            tx.send(0, Reply::Setup(SetupReply::Status(Box::new(status), vram)));
        });
    }

    /// Starts `job` (the caller has marked it started, so the window shows progress at once).
    fn setup_start(&mut self, state: &mut GuiState, job: Job) {
        let Some(loader) = self.setup.loader.clone() else {
            state.setup.running = false;
            return;
        };
        if self.setup.cancel.is_some() {
            return;
        }
        let cancel = Cancel::new();
        self.setup.cancel = Some(cancel.clone());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let result = match loader() {
                Ok((config, paths)) => run(&config, &paths, &job, &cancel, &tx).await,
                Err(error) => Err(DownloadError::Failed(error)),
            };
            let finished = match result {
                Ok(()) => Ok(()),
                Err(DownloadError::Cancelled) => Err(None),
                Err(error) => Err(Some(format!("The download stopped: {error}"))),
            };
            tx.send(0, Reply::Setup(SetupReply::Finished(finished)));
        });
    }
}

/// What one download fetches.
enum Job {
    /// The engine, when it is missing.
    Chat,
    /// NVIDIA's libraries Audio needs on the graphics card (task 18.5).
    AudioGpu,
    /// What Images lacks: its engine and/or NVIDIA's libraries (task 19.77).
    Images { engine: bool, cuda: bool },
}

async fn run(
    config: &Config,
    paths: &AppPaths,
    job: &Job,
    cancel: &Cancel,
    tx: &crate::backend::ReplySender,
) -> Result<(), DownloadError> {
    let client = setup::download_client()?;
    // Progress is sent at most once per 0.2 % (a redraw each), not on every network chunk.
    let last = AtomicU64::new(u64::MAX);
    let report = |step: Step| {
        let p = &step.progress;
        let mark =
            (p.bytes_done * 500).checked_div(p.bytes_total).unwrap_or(0) + 1000 * step.stage as u64;
        if last.swap(mark, Ordering::Relaxed) != mark {
            tx.send(0, Reply::Setup(SetupReply::Step(step)));
        }
    };
    match job {
        Job::AudioGpu => {
            let parts = setup::parts();
            let platform = setup::this_platform();
            setup::install_cuda(paths, parts, &platform, &client, cancel, &report).await?;
            return Ok(());
        }
        Job::Images { engine, cuda } => {
            let (parts, platform) = (setup::parts(), setup::this_platform());
            if *engine {
                setup::install_image_engine(paths, parts, &platform, &client, cancel, &report)
                    .await?;
            }
            if *cuda {
                setup::install_cuda(paths, parts, &platform, &client, cancel, &report).await?;
            }
            return Ok(());
        }
        Job::Chat => {}
    }
    let status = setup::status(config, paths);
    if status.engine == EngineSource::Missing {
        setup::install_engine(
            paths,
            setup::parts(),
            &setup::this_platform(),
            &client,
            cancel,
            &report,
        )
        .await?;
    }
    Ok(())
}
