//! Window polling, reply application and close handling for `Backend`.

use std::time::Duration;

use super::{Backend, Reply, STATUS_POLL};
use crate::engine_state::EngineEvent;
use crate::image_backend::ImageReply;
use crate::state::GuiState;

impl Backend {
    /// Called every frame. Poll faster while a model is loading.
    pub fn tick(&mut self, state: &mut GuiState, track_idle_models: bool) -> Option<Duration> {
        let mut next = self.hub_tick(state).then_some(STATUS_POLL);
        let model_poll = if state.wants_model_status() {
            Some(STATUS_POLL)
        } else {
            track_idle_models.then_some(Duration::from_secs(5))
        };
        if let Some(interval) = model_poll {
            if self.models_at.is_none_or(|at| at.elapsed() >= interval) && !state.engine_busy() {
                self.poll_models(state);
            }
            next = Some(next.map_or(interval, |n: Duration| n.min(interval)));
        }
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio_backend.as_mut() {
            for after in [audio.tick(), audio.tick_generation(state)]
                .into_iter()
                .flatten()
            {
                next = Some(next.map_or(after, |current: Duration| current.min(after)));
            }
        }
        next
    }

    /// Unloads what has gone unused for its "Keep loaded" time, and keeps an eye on
    /// others using the chat model. Returns when to look again.
    pub fn idle_tick(&mut self, state: &mut GuiState) -> Option<Duration> {
        let (actions, again) = state.idle_step(std::time::Instant::now());
        for action in actions {
            self.perform(state, action);
        }
        let due = self
            .activity_at
            .is_none_or(|at| at.elapsed() >= crate::idle_unload::LOOK);
        if due && let Some(model) = state.idle_watched_model() {
            self.activity_at = Some(std::time::Instant::now());
            let (router, tx) = (self.router.clone(), self.tx.clone());
            self.rt.spawn(async move {
                if let Ok((busy, seen)) = router.activity(&model).await {
                    tx.send(0, Reply::ChatActivity(busy, seen));
                }
            });
        }
        again
    }

    /// Applies every reply that arrived since the last frame.
    pub fn poll(&mut self, state: &mut GuiState) {
        self.poll_mcp();
        while let Ok((id, reply)) = self.rx.try_recv() {
            self.apply_reply(state, id, reply);
        }
    }

    fn apply_reply(&mut self, state: &mut GuiState, id: u64, reply: Reply) {
        #[cfg(feature = "audio")]
        let had_lease = state.audio.lease.is_some();
        log_failure(&reply);
        let engine_event = match reply {
            Reply::Engine(event) => {
                state.on_engine(&event);
                self.after_engine_event(state, &event);
                None
            }
            Reply::Setup(reply) => {
                use crate::setup_ui::SetupReply;
                let done = matches!(reply, SetupReply::Finished(Ok(())));
                if matches!(reply, SetupReply::Finished(_)) {
                    // The job is over (done, stopped or failed): a new one may start.
                    self.setup.cancel = None;
                }
                let chat_job = !state.setup.audio_gpu_job && !state.setup.image_job;
                state.setup.on_reply(reply);
                state.preselect_starter();
                if done {
                    self.setup_check();
                    self.refresh_image_ready(state);
                    // The engine may be new: start it now, not at the next minute's try.
                    if chat_job {
                        self.retry_engine(state);
                        self.fetch_models(state);
                    }
                }
                None
            }
            Reply::Hub(reply) => {
                self.on_hub_reply(&reply);
                // A finished download or a new list may mean the picture model is there now.
                if matches!(
                    reply,
                    crate::hub_state::HubReply::DownloadFinished { .. }
                        | crate::hub_state::HubReply::Entries { .. }
                ) {
                    self.refresh_image_ready(state);
                }
                self.after_improve_download(state, &reply);
                Some(Reply::Hub(reply))
            }
            Reply::Image(ImageReply::NeedsImproveModel(pending)) => {
                self.download_improve(state, pending);
                None
            }
            // A new models folder may hold the chat models setup was asking for.
            Reply::ModelsFolder(Ok(Some(note))) => {
                self.setup_check();
                Some(Reply::ModelsFolder(Ok(Some(note))))
            }
            Reply::ChatActivity(busy, seen) => {
                state.idle.on_chat_requests(busy, seen);
                None
            }
            other => Some(other),
        };
        if let Some(reply) = engine_event {
            state.on_reply(id, reply);
        }
        #[cfg(feature = "audio")]
        if had_lease && state.audio.lease.is_none() {
            self.fetch_models(state);
        }
    }
}

/// Records failures the window shows to the user in the error log too, so they can be looked
/// at later. The model list is left out: it fails on every poll while the engine is off.
fn log_failure(reply: &Reply) {
    let failure = match reply {
        Reply::Failed(error) => Some(("chat request", error.as_str())),
        Reply::ModelOp {
            load,
            result: Err(error),
            ..
        } => Some((
            if *load { "load model" } else { "unload model" },
            error.as_str(),
        )),
        Reply::ModelsFolder(Err(error)) => Some(("change models folder", error.as_str())),
        Reply::Engine(EngineEvent::Failed(error)) => Some(("start engine", error.as_str())),
        Reply::CliOpened(Err(error)) => Some(("open CLI", error.as_str())),
        _ => None,
    };
    if let Some((action, error)) = failure {
        tracing::error!(action, "desktop app: {error}");
    }
    if let Reply::ImportPicked { problems, .. } = reply {
        for problem in problems {
            tracing::error!(action = "import chats", "desktop app: {problem}");
        }
    }
}

impl Backend {
    /// Waits for the next reply and applies it (tests); `false` if none can come.
    #[cfg(test)]
    pub async fn next(&mut self, state: &mut GuiState) -> bool {
        match self.rx.recv().await {
            Some((id, reply)) => {
                self.apply_reply(state, id, reply);
                true
            }
            None => false,
        }
    }

    /// Window closed: stop everything still running and save the chat.
    pub fn shutdown(&mut self, state: &mut GuiState) {
        if let Some(task) = self.models_task.take() {
            task.abort();
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        state.cancel();
        self.engine.stop();
        if let Some(image) = self.image_backend.as_mut() {
            image.shutdown();
        }
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio_backend.as_mut() {
            audio.shutdown();
        }
        self.save(state);
    }

    /// Images' right bar shows what is installed; read it again after an install.
    pub(crate) fn refresh_image_ready(&self, state: &mut GuiState) {
        if let Some(image) = self.image_backend.as_ref() {
            image.refresh_ready(state);
        }
    }
}
