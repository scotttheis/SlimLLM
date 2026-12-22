//! Shared operations: the one type every front end (GUI, MCP, CLI) calls for Images.

use std::sync::Arc;

use slimllm_core::engine::lease::{self, LeaseCheck};
use slimllm_core::paths::AppPaths;
use tokio::sync::watch;

use crate::error::{ImageError, Result};
use crate::ops_types::{Cleared, SendRequest, Started, Status};
use crate::probe::MemoryProbe;
use crate::store::Store;
use crate::store_types::Conversation;
use crate::worker::{
    self, BundleFinder, ImageDeps, ProgramFinder, WorkerHandle, real_bundle_finder,
};
use crate::worker_improve::check_improve;

/// What is installed, for status lines: the model, the engine program, the CUDA libraries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    pub model: bool,
    pub engine: bool,
    pub cuda: bool,
}

pub struct Images {
    handle: WorkerHandle,
    paths: AppPaths,
    bundle_models_dir: std::path::PathBuf,
    engine_program: ProgramFinder,
    cuda_ok: crate::worker_types::CudaCheck,
    find: BundleFinder,
    memory: Arc<dyn MemoryProbe>,
    improve_finder: BundleFinder,
}

impl Images {
    /// Starts the worker task on `rt`.
    #[must_use]
    pub fn spawn(rt: &tokio::runtime::Handle, deps: ImageDeps) -> Self {
        let find = real_bundle_finder(&deps.paths, &deps.bundle_models_dir);
        Self::spawn_with(rt, deps, find)
    }

    pub(crate) fn spawn_with(
        rt: &tokio::runtime::Handle,
        deps: ImageDeps,
        find: BundleFinder,
    ) -> Self {
        let paths = deps.paths.clone();
        let bundle_models_dir = deps.bundle_models_dir.clone();
        let engine_program = Arc::clone(&deps.engine_program);
        let cuda_ok = Arc::clone(&deps.cuda_ok);
        let memory = Arc::clone(&deps.memory);
        let improve_finder = Arc::clone(&deps.improve_finder);
        let handle = worker::spawn_with(rt, deps, Arc::clone(&find));
        Self {
            handle,
            paths,
            bundle_models_dir,
            engine_program,
            cuda_ok,
            find,
            memory,
            improve_finder,
        }
    }

    /// Register a compatible local model by folder without copying its weights.
    pub fn add_model(&self, folder: &std::path::Path) -> Result<crate::own_models::LocalModel> {
        crate::own_models::add(self.paths.data_dir(), folder)
    }

    /// Register every compatible picture model inside a selected folder without copying weights.
    pub fn add_models(
        &self,
        folder: &std::path::Path,
    ) -> Result<Vec<crate::own_models::LocalModel>> {
        crate::own_models::add_all(self.paths.data_dir(), folder)
    }

    #[must_use]
    pub fn local_models(&self) -> Vec<crate::own_models::LocalModel> {
        crate::own_models::list(self.paths.data_dir())
    }

    #[must_use]
    pub fn selected_model(&self) -> Option<String> {
        crate::own_models::selected(self.paths.data_dir()).or_else(|| {
            Some(crate::bundle::default_id(
                &self.bundle_models_dir,
                &self.paths.models_dir().join("Image"),
                self.paths.data_dir(),
            ))
        })
    }

    #[must_use]
    pub fn built_in_ready(&self) -> bool {
        crate::bundle::locate_bundle(
            &self.bundle_models_dir,
            &self.paths.models_dir().join("Image"),
            self.paths.data_dir(),
        )
        .is_ok()
    }

    /// Whether the shipped model with this id is on this PC.
    #[must_use]
    pub fn shipped_ready(&self, id: &str) -> bool {
        crate::Catalog::by_id(id).is_some_and(|catalog| {
            crate::bundle::locate_in(
                &catalog,
                &slimllm_core::models::places::Places::load(self.paths.data_dir()),
                &self.bundle_models_dir,
                &self.paths.models_dir().join("Image"),
            )
            .is_ok()
        })
    }

    /// Switch between the built-in model and a registered local model.
    pub async fn select_model(&self, id: String) -> Result<()> {
        self.handle.select_model(id).await
    }

    /// Returns at once, after the turn is stored and the job queued.
    /// Errors `Busy` or `BadRequest` immediately.
    pub async fn send(&self, request: SendRequest) -> Result<Started> {
        self.handle.send(request).await
    }

    /// Same inputs, new seed. The new turn replaces `turn`, whose picture is deleted first.
    pub async fn retry(&self, conversation: &str, turn: &str) -> Result<Started> {
        self.handle.retry(conversation, turn).await
    }

    /// Takes `turn` out of the conversation and deletes its picture; returns the removed
    /// turn. Its copies of attached pictures stay until the conversation is deleted, so
    /// they can be used again. Refused while a picture is being made in the conversation.
    pub fn undo(&self, conversation: &str, turn: &str) -> Result<crate::store_types::Turn> {
        if self.busy(conversation) {
            return Err(ImageError::Store(
                "A picture is being made in this conversation.".into(),
            ));
        }
        let store = &self.handle.store;
        let removed = store.remove_turn(conversation, turn)?;
        store.discard(conversation, &removed, false);
        Ok(removed)
    }

    /// The finished picture of `turn` (`None`: the latest one) made again, better, as a new
    /// turn. Errors `CardTooSmall` or `NeedsImproveModel` with nothing stored.
    pub async fn improve(&self, conversation: &str, turn: Option<&str>) -> Result<Started> {
        self.handle.improve(conversation, turn).await
    }

    /// The finished picture of `turn` at `factor` (2, 4, 6 or 8) times its width and
    /// height, as a new turn below. Returns at once, like [`Images::send`].
    pub async fn upscale(&self, conversation: &str, turn: &str, factor: u32) -> Result<Started> {
        self.handle.upscale(conversation, turn, factor).await
    }

    /// Whether [`Images::improve`] could start: the card is big enough and the model is
    /// downloaded. Reads the graphics card, so keep it off the UI thread.
    pub fn improve_ready(&self) -> Result<()> {
        check_improve(&*self.memory, &self.improve_finder)
    }

    /// Stops the running job; the turn ends as `Stopped`.
    pub fn stop(&self) {
        self.handle.stop();
    }

    #[must_use]
    pub fn status(&self) -> Status {
        self.handle.status.borrow().clone()
    }

    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Status> {
        self.handle.status.clone()
    }

    /// Takes the GPU the way a picture does and loads the model; returns when it is in. It
    /// stays until [`Images::release`].
    pub async fn load(&self) -> Result<()> {
        self.handle.load().await
    }

    /// The model is loaded here, or by another running SlimLLM program.
    #[must_use]
    pub fn loaded(&self) -> bool {
        self.status().loaded || self.loaded_elsewhere()
    }

    /// Another living program holds the Images lease and has its picture engine running.
    #[must_use]
    pub fn loaded_elsewhere(&self) -> bool {
        let foreign = |held: &lease::Lease| {
            held.owner == lease::Owner::Images.as_str()
                && held.pid != std::process::id()
                && held.child_pid.is_some()
        };
        match lease::check_lease(&self.paths) {
            LeaseCheck::Held(held) => foreign(&held),
            LeaseCheck::Unavailable => true,
            LeaseCheck::Free | LeaseCheck::Stale(_) => false,
        }
    }

    /// Stops the engine and gives the GPU back; waits until done.
    pub async fn release(&self) -> Result<()> {
        self.handle.release().await
    }

    /// See [`WorkerHandle::keep_for`].
    pub async fn keep_for(&self, minutes: Option<u32>) {
        self.handle.keep_for(minutes).await;
    }

    /// List, rename and export. Use [`Images::open`] and [`Images::delete`] for those two.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.handle.store
    }

    /// Opens a conversation; a turn left `running` by a dead program shows as failed.
    pub fn open(&self, id: &str) -> Result<Conversation> {
        let current = self.status().current;
        let making_here = |turn: &str| {
            current
                .as_ref()
                .is_some_and(|c| c.conversation == id && c.turn == turn)
        };
        self.handle.store.open(id, &making_here, self.lease_alive())
    }

    /// Deletes a conversation; refused while a picture is being made in it. Takes no care
    /// of the pictures: what the person asks for goes through [`Images::delete_kept`].
    pub fn delete(&self, id: &str) -> Result<()> {
        self.handle.store.delete(id, self.busy(id))
    }

    /// Deletes a conversation only once every picture of it is confirmed in the Output
    /// folder. Copies, so call it off the UI thread.
    pub fn delete_kept(&self, id: &str) -> Result<()> {
        let store = &self.handle.store;
        let folder = store.output().folder.ok_or(ImageError::NoOutput)?;
        if self.busy(id) {
            // Refused here: if the picture ended now, it would go uncopied.
            return store.delete(id, true);
        }
        let conversation = self.open(id)?;
        for turn in conversation.turns.iter().filter(|t| t.result.is_some()) {
            if let Err(error) = store.copy_out(id, &turn.id) {
                tracing::warn!(%error, id, "could not copy a picture before deleting");
            }
        }
        // Read again: another program may have finished a picture meanwhile.
        let now = self.open(id)?;
        if now
            .turns
            .iter()
            .any(|t| t.result.is_some() && !store.confirmed(t))
        {
            return Err(ImageError::Store(format!(
                "Kept 1 conversation: its pictures could not be copied to {}.",
                folder.display()
            )));
        }
        self.delete(id)
    }

    /// [`Images::delete_kept`] on every listed conversation.
    pub fn clear_all(&self) -> Result<Cleared> {
        let store = &self.handle.store;
        let mut cleared = Cleared {
            folder: store.output().folder.ok_or(ImageError::NoOutput)?,
            ..Cleared::default()
        };
        for summary in store.list() {
            if self.busy(&summary.id) {
                cleared.kept_busy += 1;
            } else if let Err(error) = self.delete_kept(&summary.id) {
                tracing::warn!(%error, id = summary.id, "kept a conversation");
                cleared.kept_uncopied += 1;
            } else {
                cleared.deleted += 1;
            }
        }
        Ok(cleared)
    }

    /// A picture is being made in `id`, here or by another program.
    fn busy(&self, id: &str) -> bool {
        self.status().current.is_some_and(|c| c.conversation == id)
            || self.made_by_another_program(id)
    }

    /// Cheap and synchronous.
    #[must_use]
    pub fn ready(&self) -> Ready {
        Ready {
            model: (self.find)().is_ok(),
            engine: (self.engine_program)().is_some(),
            cuda: (self.cuda_ok)().is_ok(),
        }
    }

    /// App exit: cancels the job and gives the GPU back.
    pub async fn shutdown(self) {
        self.handle.shutdown().await;
    }

    /// Another living program holds the Images lease and a turn of `id` is still running.
    fn made_by_another_program(&self, id: &str) -> bool {
        let other = match lease::check_lease(&self.paths) {
            LeaseCheck::Held(held) => {
                held.owner == lease::Owner::Images.as_str() && held.pid != std::process::id()
            }
            LeaseCheck::Unavailable => true,
            LeaseCheck::Free | LeaseCheck::Stale(_) => false,
        };
        other
            && self.handle.store.open(id, &|_| true, true).is_ok_and(|c| {
                c.turns
                    .iter()
                    .any(|t| t.status == crate::store_types::TurnStatus::Running)
            })
    }

    fn lease_alive(&self) -> bool {
        match lease::check_lease(&self.paths) {
            LeaseCheck::Held(held) => held.owner == lease::Owner::Images.as_str(),
            LeaseCheck::Unavailable => true,
            LeaseCheck::Free | LeaseCheck::Stale(_) => false,
        }
    }
}
