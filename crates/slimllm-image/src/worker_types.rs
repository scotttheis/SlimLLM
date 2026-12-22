//! What front ends and tests use to start and talk to the worker.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use slimllm_core::config::Config;
use slimllm_core::engine::handoff::{Clock, EngineHost, GpuProbe};
use slimllm_core::paths::AppPaths;
use tokio::sync::{mpsc, oneshot, watch};

use crate::api::{Cancel, ImageEngine};
use crate::bundle::{ImageBundle, default_id, locate_in};
use crate::error::{ImageError, Result};
use crate::improve::locate_improve;
use crate::ops_types::{SendRequest, Started, Status};
use crate::own_models;
use crate::probe::MemoryProbe;
use crate::store::Store;
use crate::upscale::Upscaler;
use slimllm_core::models::places::Places;

pub type CudaCheck = Arc<dyn Fn() -> std::result::Result<(), String> + Send + Sync>;

/// Looks the installed model up each time it is asked (it can be installed while running).
pub type BundleFinder = Arc<dyn Fn() -> Result<ImageBundle> + Send + Sync>;

/// Looks the image engine program up each time it is asked.
pub type ProgramFinder = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// The real model lookup: a registered place, then `bundle_models_dir`, then the legacy
/// `<models folder>/Image` folder.
#[must_use]
pub fn real_bundle_finder(paths: &AppPaths, bundle_models_dir: &Path) -> BundleFinder {
    let default_dir = paths.models_dir().join("Image");
    let images_dir = bundle_models_dir.to_path_buf();
    let data_dir = paths.data_dir().to_path_buf();
    Arc::new(move || {
        let id = own_models::selected(&data_dir)
            .unwrap_or_else(|| default_id(&images_dir, &default_dir, &data_dir));
        match crate::Catalog::by_id(&id) {
            Some(catalog) => locate_in(
                &catalog,
                &Places::load(&data_dir),
                &images_dir,
                &default_dir,
            ),
            None => own_models::registered(&data_dir, &id)?.bundle(),
        }
    })
}

/// The lookup for Improve: the same folders as [`real_bundle_finder`], through
/// [`locate_improve`].
#[must_use]
pub fn real_improve_finder(paths: &AppPaths, bundle_models_dir: &Path) -> BundleFinder {
    let default_dir = paths.models_dir().join("Image");
    let images_dir = bundle_models_dir.to_path_buf();
    let data_dir = paths.data_dir().to_path_buf();
    Arc::new(move || locate_improve(&images_dir, &default_dir, &data_dir))
}

/// An `idle_release` that never runs out: the model stays until it is released.
pub const KEEP_LOADED: Duration = Duration::MAX;

/// An `idle_release` meaning "as the Images Keep loaded box says", read after each job.
pub const FOLLOW_SETTING: Duration = Duration::from_secs(u64::MAX - 1);

/// How long to stay loaded after a job.
#[must_use]
pub fn idle_time(paths: &AppPaths, idle_release: Duration, own: Option<u32>) -> Duration {
    if idle_release != FOLLOW_SETTING {
        return idle_release;
    }
    let saved = || slimllm_core::keep_loaded::KeepLoaded::load(paths.data_dir()).images;
    match own.unwrap_or_else(saved) {
        0 => KEEP_LOADED,
        minutes => Duration::from_secs(u64::from(minutes) * 60),
    }
}

/// Everything the worker needs; tests pass fakes.
pub struct ImageDeps {
    pub paths: AppPaths,
    pub config: Config,
    pub engine: Box<dyn ImageEngine>,
    pub memory: Arc<dyn MemoryProbe>,
    pub host: Arc<dyn EngineHost>,
    pub gpu: Arc<dyn GpuProbe>,
    pub clock: Arc<dyn Clock>,
    pub idle_release: Duration,
    pub bundle_models_dir: PathBuf,
    pub engine_program: ProgramFinder,
    /// `Err(list of what is missing)` when the CUDA libraries are not all there.
    pub cuda_ok: CudaCheck,
    /// The Improve model lookup (`NeedsImproveModel` when it is not downloaded).
    pub improve_finder: BundleFinder,
    pub upscaler: Arc<dyn Upscaler>,
}

pub enum Command {
    Send(SendRequest, oneshot::Sender<Result<Started>>),
    Retry {
        conversation: String,
        turn: String,
        reply: oneshot::Sender<Result<Started>>,
    },
    Improve {
        conversation: String,
        /// `None`: the latest finished picture.
        turn: Option<String>,
        reply: oneshot::Sender<Result<Started>>,
    },
    Upscale {
        conversation: String,
        turn: String,
        factor: u32,
        reply: oneshot::Sender<Result<Started>>,
    },
    Release(oneshot::Sender<Result<()>>),
    Load(oneshot::Sender<Result<()>>),
    Select(String, oneshot::Sender<Result<()>>),
    /// The caller's own "Keep loaded" minutes (`None`: the person's box again).
    Keep(Option<u32>),
    Shutdown,
}

/// How front ends talk to the worker.
pub struct WorkerHandle {
    pub store: Store,
    pub status: watch::Receiver<Status>,
    pub(crate) tx: mpsc::Sender<Command>,
    pub(crate) cancel: Arc<Mutex<Cancel>>,
}

fn gone() -> ImageError {
    ImageError::Engine("the image worker has stopped".into())
}

impl WorkerHandle {
    pub async fn send(&self, request: SendRequest) -> Result<Started> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(Command::Send(request, reply))
            .await
            .map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    pub async fn retry(&self, conversation: &str, turn: &str) -> Result<Started> {
        let (reply, answer) = oneshot::channel();
        let command = Command::Retry {
            conversation: conversation.to_string(),
            turn: turn.to_string(),
            reply,
        };
        self.tx.send(command).await.map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    pub async fn improve(&self, conversation: &str, turn: Option<&str>) -> Result<Started> {
        let (reply, answer) = oneshot::channel();
        let command = Command::Improve {
            conversation: conversation.to_string(),
            turn: turn.map(str::to_string),
            reply,
        };
        self.tx.send(command).await.map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    pub async fn upscale(&self, conversation: &str, turn: &str, factor: u32) -> Result<Started> {
        let (reply, answer) = oneshot::channel();
        let command = Command::Upscale {
            conversation: conversation.to_string(),
            turn: turn.to_string(),
            factor,
            reply,
        };
        self.tx.send(command).await.map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    /// Stops the running job; the turn ends as `Stopped`.
    pub fn stop(&self) {
        self.cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cancel();
    }

    pub async fn release(&self) -> Result<()> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(Command::Release(reply))
            .await
            .map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    /// Loads the model and keeps it until [`Self::release`].
    pub async fn load(&self) -> Result<()> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(Command::Load(reply))
            .await
            .map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    pub async fn select_model(&self, id: String) -> Result<()> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(Command::Select(id, reply))
            .await
            .map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    /// Minutes to stay loaded for this program only, instead of the person's box (0: until
    /// released). Works only where `idle_release` is [`FOLLOW_SETTING`].
    pub async fn keep_for(&self, minutes: Option<u32>) {
        let _ = self.tx.send(Command::Keep(minutes)).await;
    }

    /// Cancels the job, gives the GPU back and ends the worker.
    pub async fn shutdown(&self) {
        self.stop();
        let _ = self.tx.send(Command::Shutdown).await;
        self.tx.closed().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keep_loaded_box_decides_only_when_asked_to() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_roots(dir.path().into(), dir.path().into(), None);
        let minute = Duration::from_secs(60);
        assert_eq!(idle_time(&paths, FOLLOW_SETTING, None), KEEP_LOADED);
        let keep = slimllm_core::keep_loaded::KeepLoaded {
            images: 2,
            ..Default::default()
        };
        keep.save(paths.data_dir()).unwrap();
        assert_eq!(idle_time(&paths, FOLLOW_SETTING, None), 2 * minute);
        assert_eq!(idle_time(&paths, FOLLOW_SETTING, Some(3)), 3 * minute);
        assert_eq!(idle_time(&paths, minute, Some(9)), minute);
    }
}
