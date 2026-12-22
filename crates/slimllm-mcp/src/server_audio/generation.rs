//! Audio MCP runtime: starting generation jobs and taking the GPU lease.

use super::*;

impl AudioRuntime {
    pub(crate) async fn start_generation(
        &self,
        config: &Config,
        paths: &AppPaths,
        model_id: Option<String>,
        device_override: Option<Device>,
        job: Job,
    ) -> Result<Value, String> {
        self.finish_terminal(paths).await;
        let live = matches!(&job, Job::LiveStream { .. });
        let (session, narrators, live_gap_ms) = {
            let mut state = self.state.lock().await;
            state.refresh_playback();
            if state.starting || state.worker.is_some() {
                return Err("Audio generation is already active; use audio_status, audio_pause, audio_continue or audio_stop.".into());
            }
            if state.export.is_some() {
                return Err(
                    "Wait for the current Audio export to finish before generating.".into(),
                );
            }
            if state.playback.active {
                return Err("Stop Audio playback before starting another generation job.".into());
            }
            if say_is_active(&state) {
                return Err(
                    "Wait for direct Audio speech to finish before starting generation.".into(),
                );
            }
            let session = state
                .session
                .clone()
                .ok_or_else(|| "Open or create an Audio book first.".to_owned())?;
            let live_gap_ms = if live {
                session
                    .lock()
                    .map_err(|_| "The Audio book is locked.".to_owned())?
                    .book()
                    .settings
                    .pause_line_ms
            } else {
                0
            };
            let ids = match &job {
                Job::GenerateSelected(ids) => Some(ids.as_slice()),
                Job::Regen(id) => Some(std::slice::from_ref(id)),
                Job::LiveStream { from } => Some(std::slice::from_ref(from)),
                _ => None,
            };
            if let Some(ids) = ids {
                if ids.is_empty() {
                    return Err("line_ids cannot be empty.".into());
                }
                let book = session
                    .lock()
                    .map_err(|_| "The Audio book is locked.".to_owned())?;
                for id in ids {
                    if !book.book().lines.iter().any(|line| line.id == *id) {
                        return Err(format!("Audio line '{id}' was not found."));
                    }
                }
            }
            let narrators = match &state.narrators {
                Some(store) => Arc::clone(store),
                None => {
                    let store =
                        NarratorStore::load(paths.data_dir()).map_err(|error| error.to_string())?;
                    let store = Arc::new(RwLock::new(store));
                    state.narrators = Some(Arc::clone(&store));
                    store
                }
            };
            state.starting = true;
            (session, narrators, live_gap_ms)
        };
        let live_output = if live {
            match self.audio_output().await {
                Ok(output) => Some(output),
                Err(error) => {
                    self.clear_starting().await;
                    return Err(error);
                }
            }
        } else {
            None
        };

        let installed = self.options.factory.installed(&config.audio);
        let requested_model = model_id.clone();
        let model = if let Some(id) = requested_model.as_deref() {
            installed.into_iter().find(|model| model.id == id)
        } else {
            installed.into_iter().next()
        }
        .ok_or_else(|| {
            if let Some(id) = model_id.as_deref() {
                format!("Audio model '{id}' is not ready. Check audio_list_models.")
            } else {
                "No ready Audio speech model is installed. Check audio_list_models.".into()
            }
        });
        let model = match model {
            Ok(model) => model,
            Err(error) => {
                self.clear_starting().await;
                return Err(error);
            }
        };
        let device = device_override.unwrap_or(match config.audio.device {
            AudioDevice::Gpu => Device::Gpu,
            AudioDevice::Cpu => Device::Cpu,
        });
        let taken = if device == Device::Gpu {
            match gpu::take_gpu(
                self.options.host.as_ref(),
                self.options.probe.as_ref(),
                paths,
                &model.id,
            )
            .await
            {
                Ok(taken) => Some(taken),
                Err(error) => {
                    self.clear_starting().await;
                    return Err(error.to_string());
                }
            }
        } else {
            None
        };
        let factory = Arc::clone(&self.options.factory);
        let model_for_load = model.clone();
        let loaded = match tokio::task::spawn_blocking(move || {
            factory.load(&model_for_load, device)
        })
        .await
        {
            Ok(result) => result.map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let engine = match loaded {
            Ok(engine) => engine,
            Err(error) => {
                if let Some(taken) = taken {
                    let _ = self.give_back(taken, paths).await;
                }
                self.clear_starting().await;
                return Err(error);
            }
        };
        let mut worker = spawn_worker(engine, session, narrators);
        let live_receiver = if live {
            Some(worker.take_live_audio())
        } else {
            None
        };
        if let Err(error) = worker.send(WorkerCmd::Start(job)) {
            drop(live_receiver);
            worker.shutdown();
            if let Some(taken) = taken {
                let _ = self.give_back(taken, paths).await;
            }
            self.clear_starting().await;
            return Err(format!("Could not start Audio generation: {error}"));
        }
        let live_player = live_receiver.map(|receiver| {
            LivePlayer::spawn(
                live_output.expect("live requests create an output"),
                receiver,
                live_gap_ms,
            )
        });
        {
            let mut state = self.state.lock().await;
            state.starting = false;
            state.worker = Some(worker);
            if live {
                state.playback = PlaybackStatus {
                    active: true,
                    paused: false,
                    mode: Some("live".into()),
                    state: "starting".into(),
                    current_line_id: None,
                    done: 0,
                    total: 0,
                    error: None,
                };
                state.live_player = live_player;
            }
            state.taken_gpu = taken;
            state.generation = GenerationStatus {
                active: true,
                state: "preparing".into(),
                model: Some(model.id.clone()),
                device: Some(if device == Device::Gpu { "gpu" } else { "cpu" }.into()),
                done: 0,
                total: 0,
                failed: Vec::new(),
                error: None,
            };
            state.last_gpu_message = Some(match device {
                Device::Gpu => format!(
                    "Audio holds the GPU for model '{}'; Chat and API clients are paused until generation stops. The lease will be returned automatically when generation completes.",
                    model.id
                ),
                Device::Cpu => "Audio is using the CPU; no GPU lease is held.".into(),
            });
        }
        let runtime = self.clone();
        let path_copy = paths.clone();
        tokio::spawn(async move { runtime.watch_generation(path_copy).await });
        Ok(json!({
            "started": true,
            "model": model.id,
            "device": if device == Device::Gpu { "gpu" } else { "cpu" },
            "gpu_lease": device == Device::Gpu,
            "message": if device == Device::Gpu {
                "Audio has taken the GPU; Chat and API clients are paused until generation finishes. The lease will be returned automatically."
            } else {
                "Audio is generating on the CPU; Chat keeps the GPU."
            }
        }))
    }
}
