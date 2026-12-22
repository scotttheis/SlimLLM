//! Audio MCP runtime: construction, shared stores and book playback.

use super::*;

impl AudioRuntime {
    pub(crate) fn new(options: AudioRuntimeOptions) -> Self {
        Self {
            options: Arc::new(options),
            state: Arc::new(Mutex::new(AudioState::default())),
            output_lock: Arc::new(Mutex::new(())),
            downloads: Arc::default(),
        }
    }

    pub(super) async fn narrator_store(
        &self,
        data_dir: &Path,
    ) -> Result<Arc<RwLock<NarratorStore>>, String> {
        let mut state = self.state.lock().await;
        if let Some(store) = &state.narrators {
            return Ok(Arc::clone(store));
        }
        let store = NarratorStore::load(data_dir).map_err(|error| error.to_string())?;
        let store = Arc::new(RwLock::new(store));
        state.narrators = Some(Arc::clone(&store));
        Ok(store)
    }

    pub(crate) fn models(&self, config: &Config) -> Vec<ModelEntry> {
        self.options.factory.installed(&config.audio)
    }

    pub(super) async fn audio_output(&self) -> Result<Arc<dyn AudioOut>, String> {
        let _output_guard = self.output_lock.lock().await;
        if let Some(output) = self.state.lock().await.output.clone() {
            return Ok(output);
        }
        let factory = Arc::clone(&self.options.output_factory);
        let output = tokio::task::spawn_blocking(move || factory())
            .await
            .map_err(|error| format!("Could not open Audio output: {error}"))??;
        let mut state = self.state.lock().await;
        if let Some(existing) = &state.output {
            return Ok(Arc::clone(existing));
        }
        state.output = Some(Arc::clone(&output));
        Ok(output)
    }

    pub(crate) async fn play(&self, line_ids: Option<Vec<String>>) -> Result<Value, String> {
        let output = self.audio_output().await?;
        let mut state = self.state.lock().await;
        state.refresh_playback();
        // While a job runs, omitting line_ids plays its finished lines and then the others
        // as they finish.
        let generating = state.worker.as_ref().is_some_and(WorkerHandle::is_busy);
        let follow = generating && line_ids.is_none() && state.along.is_some();
        if state.starting || say_is_active(&state) || (generating && state.along.is_none()) {
            return Err(busy_message(&state, "playback"));
        }
        if state.export.is_some() {
            return Err("Wait for the Audio export to finish before playback.".into());
        }
        if state.playback.active {
            return Err(
                "Audio playback is already active; stop it before starting another run.".into(),
            );
        }
        let session = state
            .session
            .clone()
            .ok_or_else(|| "Open or create an Audio book first.".to_owned())?;
        let session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let book = session.book();
        let ready = follow
            .then_some(state.along.as_mut())
            .flatten()
            .map(|along| {
                along.restart();
                along.ready(book)
            });
        if let Some(ids) = line_ids.as_ref() {
            if ids.is_empty() {
                return Err("line_ids cannot be empty; omit them to play from the start.".into());
            }
            for id in ids {
                let line = book
                    .lines
                    .iter()
                    .find(|line| line.id == *id)
                    .ok_or_else(|| format!("Audio line '{id}' was not found."))?;
                if line.status != LineStatus::Done || line.audio.is_none() {
                    return Err(format!("Audio line '{id}' has no completed audio to play."));
                }
            }
        }
        let items: Vec<_> = book
            .lines
            .iter()
            .filter(|line| {
                line.status == LineStatus::Done
                    && line.audio.is_some()
                    && line_ids
                        .as_ref()
                        .or(ready.as_ref())
                        .is_none_or(|ids| ids.iter().any(|id| id == &line.id))
            })
            .map(|line| {
                Ok(PlayItem {
                    id: line.id.clone(),
                    path: session
                        .audio_path(&line.id)
                        .map_err(|error| error.to_string())?,
                })
            })
            .collect::<Result<_, String>>()?;
        if items.is_empty() && !follow {
            return Err("No generated Audio is available to play.".into());
        }
        let total = items.len();
        let gap_ms = book.settings.pause_line_ms;
        drop(session);
        if state.player.is_none() {
            state.player = Some(Player::new(output).map_err(|error| error.to_string())?);
        }
        let (more, later) = std::sync::mpsc::channel();
        state.more = follow.then_some(more);
        let player = state
            .player
            .as_ref()
            .ok_or_else(|| "The Audio player is unavailable.".to_owned())?;
        if follow {
            player.play_along(items, later, gap_ms)
        } else {
            player.play(items, gap_ms)
        }
        .map_err(|error| error.to_string())?;
        state.playback = PlaybackStatus {
            active: true,
            paused: false,
            mode: Some("files".into()),
            state: "playing".into(),
            current_line_id: None,
            done: 0,
            total,
            error: None,
        };
        Ok(
            json!({"started": true, "mode": "files", "lines": total, "from_start": line_ids.is_none(), "following_generation": follow}),
        )
    }

    pub(crate) async fn pause_playback(&self) -> Result<(), String> {
        let mut state = self.state.lock().await;
        state.refresh_playback();
        if !state.playback.active {
            return Err("Audio playback is not active.".into());
        }
        if state.playback.paused {
            return Err("Audio playback is already paused.".into());
        }
        match state.playback.mode.as_deref() {
            Some("files") => state
                .player
                .as_ref()
                .ok_or_else(|| "The Audio player is unavailable.".to_owned())?
                .pause(),
            Some("live") => state
                .live_player
                .as_ref()
                .ok_or_else(|| "The live Audio player is unavailable.".to_owned())?
                .pause(),
            _ => return Err("Audio playback is not active.".into()),
        }
        state.playback.paused = true;
        state.playback.state = "paused".into();
        Ok(())
    }

    pub(crate) async fn resume_playback(&self) -> Result<(), String> {
        let mut state = self.state.lock().await;
        state.refresh_playback();
        if !state.playback.active || !state.playback.paused {
            return Err("Audio playback is not paused.".into());
        }
        match state.playback.mode.as_deref() {
            Some("files") => state
                .player
                .as_ref()
                .ok_or_else(|| "The Audio player is unavailable.".to_owned())?
                .resume(),
            Some("live") => state
                .live_player
                .as_ref()
                .ok_or_else(|| "The live Audio player is unavailable.".to_owned())?
                .resume(),
            _ => return Err("Audio playback is not active.".into()),
        }
        state.playback.paused = false;
        state.playback.state = "playing".into();
        Ok(())
    }

    pub(crate) async fn stop_playback(&self) -> Result<(), String> {
        let mut state = self.state.lock().await;
        state.refresh_playback();
        if !state.playback.active {
            return Err("Audio playback is not active.".into());
        }
        if state.playback.mode.as_deref() == Some("live")
            && let Some(worker) = state.worker.as_ref()
            && worker.is_busy()
        {
            worker
                .send(WorkerCmd::Stop)
                .map_err(|error| format!("Could not stop live Audio generation: {error}"))?;
        }
        match state.playback.mode.as_deref() {
            Some("files") => {
                state.more = None;
                if let Some(player) = state.player.as_ref() {
                    player.stop();
                }
            }
            Some("live") => {
                if let Some(player) = state.live_player.as_ref() {
                    player.stop();
                }
            }
            _ => return Err("Audio playback is not active.".into()),
        }
        state.playback.active = false;
        state.playback.paused = false;
        state.playback.state = "stopped".into();
        state.playback.current_line_id = None;
        Ok(())
    }
}
