//! Starting generation jobs and talking to the worker.

use super::*;

impl AudioGenBackend {
    pub(super) fn start_job(
        &mut self,
        state: &mut GuiState,
        job: Job,
        engine: Option<Box<dyn SpeechEngine>>,
    ) {
        if self.export.is_some() {
            reject_generation(state, "Export is in progress".into());
            return;
        }
        if self.worker_busy() {
            state.audio.book.message = Some("Generation is already running".into());
            return;
        }
        if !self.ensure_worker(state, engine) {
            return;
        }
        self.more = None;
        self.along = session_snapshot(state).and_then(|(book, _)| PlayAlong::new(&book, &job));
        self.send_worker(state, WorkerCmd::Start(job));
    }

    pub(super) fn ensure_worker(
        &mut self,
        state: &mut GuiState,
        mut engine: Option<Box<dyn SpeechEngine>>,
    ) -> bool {
        if let Some(worker) = self.worker.as_ref() {
            let current = state.audio.book.session_handle();
            let same_book = matches!(
                (&self.worker_session, &current),
                (Some(bound), Some(current)) if Arc::ptr_eq(bound, current)
            );
            if same_book {
                return true;
            }
            if worker.is_busy() {
                reject_generation(state, "Stop generation first".into());
                return false;
            }
            // Another book was opened since this worker started: it would still write into
            // the old one. Its engine moves to a new worker for the open book.
            if let Some(player) = self.live_player.take() {
                player.stop();
                player.shutdown();
            }
            self.live_poll = false;
            self.worker_session = None;
            engine = self
                .worker
                .take()
                .and_then(WorkerHandle::shutdown_and_take_engine);
        }
        if state.audio.book.session_handle().is_none() {
            reject_generation(state, "Open a book first".into());
            return false;
        }
        let Some(engine) = engine else {
            reject_generation(state, "Load an Audio model first".into());
            return false;
        };
        let Some(session) = state.audio.book.session_handle() else {
            reject_generation(state, "Open a book first".into());
            return false;
        };
        let narrators =
            crate::audio_narr_source::for_engine(Arc::clone(&self.narrator_store), engine.as_ref());
        let wake = Arc::clone(&self.wake);
        // Dsp applies the narrator's pitch, speed (when the engine has none), trim and peak
        // level (AUDIO_PLAN §3.6).
        let options = WorkerOptions::default()
            .with_post_process(Arc::new(slimllm_audio::dsp::Dsp))
            .with_wake(Box::new(move || wake()));
        self.worker_session = Some(Arc::clone(&session));
        self.worker = Some(spawn_worker_with_options(
            engine, session, narrators, options,
        ));
        true
    }

    pub(super) fn send_worker(&mut self, state: &mut GuiState, command: WorkerCmd) {
        let result = self
            .worker
            .as_ref()
            .ok_or_else(|| "The generation worker is unavailable".to_owned())
            .and_then(|worker| worker.send(command).map_err(|error| error.to_string()));
        if let Err(error) = result {
            state.audio.generating = false;
            state.audio.generation.live_streaming = false;
            state.audio.generation.phase = GenState::Idle;
            state.audio.book.message = Some(error);
        }
    }
}
