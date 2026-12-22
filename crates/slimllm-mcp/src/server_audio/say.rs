//! Audio MCP runtime: direct text-to-WAV speech (`audio_say`).

use super::*;

impl AudioRuntime {
    pub(crate) async fn start_say(
        &self,
        config: &Config,
        paths: &AppPaths,
        params: AudioSayParams,
    ) -> Result<Value, String> {
        if params.text.trim().is_empty() {
            return Err("Text to speak cannot be empty.".into());
        }
        let speed = params.speed.unwrap_or(1.0);
        if !(0.5..=2.0).contains(&speed) {
            return Err("speed must be between 0.5 and 2.0.".into());
        }
        let voice = audio_say_voice(params.voice, params.clip, params.transcript, params.prompt)?;
        validate_say_output(&params.output, params.overwrite.unwrap_or(false))?;
        let installed = self.options.factory.installed(&config.audio);
        let model = if let Some(model_id) = params.model.as_deref() {
            installed
                .into_iter()
                .find(|model| model.id == model_id)
                .ok_or_else(|| format!("Audio model '{model_id}' is not ready."))?
        } else {
            installed
                .into_iter()
                .next()
                .ok_or_else(|| "No ready Audio speech model is installed.".to_owned())?
        };
        let device = params.device.map_or(
            match config.audio.device {
                AudioDevice::Gpu => Device::Gpu,
                AudioDevice::Cpu => Device::Cpu,
            },
            Device::from,
        );
        let request = SayRequest {
            text: params.text,
            output: params.output,
            voice,
            speed,
            style: params.style,
            overwrite: params.overwrite.unwrap_or(false),
        };
        self.refresh_export().await;
        let progress = Arc::new(StdMutex::new(SayProgress {
            active: true,
            state: "queued".into(),
            output: request.output.clone(),
            model: model.id.clone(),
            device: device_name(device).into(),
            error: None,
            message: None,
        }));
        let cancel = Cancel::new();
        {
            let mut state = self.state.lock().await;
            state.refresh_playback();
            if state.starting
                || state.generation.active
                || state.worker.as_ref().is_some_and(WorkerHandle::is_busy)
                || state.export.is_some()
                || state.playback.active
                || say_is_active(&state)
            {
                return Err(
                    "Wait for other active Audio work to finish before starting direct speech."
                        .into(),
                );
            }
            state.say_task = Some(SayTask {
                cancel: cancel.clone(),
                progress: Arc::clone(&progress),
            });
        }
        let response_model = model.id.clone();
        let response_output = request.output.clone();
        let response_device = device_name(device);
        let runtime = self.clone();
        let path_copy = paths.clone();
        tokio::spawn(async move {
            runtime
                .run_say_task(path_copy, model, device, request, cancel, progress)
                .await;
        });
        Ok(json!({
            "started": true,
            "model": response_model,
            "device": response_device,
            "gpu_lease": device == Device::Gpu,
            "output": response_output,
            "message": "Direct Audio speech is running in the background. Use audio_status for progress or audio_stop to cancel it."
        }))
    }

    pub(super) async fn run_say_task(
        self,
        paths: AppPaths,
        model: ModelEntry,
        device: Device,
        request: SayRequest,
        cancel: Cancel,
        progress: Arc<StdMutex<SayProgress>>,
    ) {
        if let Err(error) = std::fs::create_dir_all(paths.data_dir()) {
            finish_say(
                &progress,
                "failed",
                Some(format!("Could not create Audio data folder: {error}")),
                None,
            );
            return;
        }
        set_say_state(
            &progress,
            if device == Device::Gpu {
                "taking GPU lease"
            } else {
                "loading model"
            },
        );
        let taken = if device == Device::Gpu {
            match gpu::take_gpu(
                self.options.host.as_ref(),
                self.options.probe.as_ref(),
                &paths,
                &model.id,
            )
            .await
            {
                Ok(taken) => Some(taken),
                Err(error) => {
                    finish_say(&progress, "failed", Some(error.to_string()), None);
                    return;
                }
            }
        } else {
            None
        };
        set_say_state(&progress, "loading model and synthesizing");
        let factory = Arc::clone(&self.options.factory);
        let task_model = model.clone();
        let task_cancel = cancel.clone();
        let task_progress = Arc::clone(&progress);
        let task_output = request.output.clone();
        let text = request.text;
        let voice = request.voice;
        let speed = request.speed;
        let style = request.style;
        let overwrite = request.overwrite;
        let result = tokio::task::spawn_blocking(move || {
            if task_cancel.is_cancelled() {
                return Err("Audio speech was cancelled.".into());
            }
            let mut engine = factory
                .load(&task_model, device)
                .map_err(|error| format!("Could not load '{}': {error}", task_model.id))?;
            set_say_state(&task_progress, "synthesizing");
            let sample_rate = engine.info().sample_rate;
            if sample_rate == 0 {
                return Err("The Audio model reported a zero sample rate.".into());
            }
            let speak_request = SpeakRequest {
                text: &text,
                voice: &voice,
                speed,
                style: style.as_deref(),
                seed: None,
            };
            let mut samples = Vec::new();
            engine
                .synthesize(&speak_request, &task_cancel, &mut |chunk| {
                    samples.extend_from_slice(chunk);
                })
                .map_err(|error| {
                    if task_cancel.is_cancelled() {
                        "Audio speech was cancelled.".to_owned()
                    } else {
                        format!("Audio speech failed: {error}")
                    }
                })?;
            if task_cancel.is_cancelled() {
                return Err("Audio speech was cancelled.".into());
            }
            set_say_state(&task_progress, "writing WAV");
            write_say_wav(&task_output, sample_rate, &samples, overwrite)?;
            Ok::<_, String>((samples.len(), sample_rate))
        })
        .await
        .map_err(|error| format!("Audio speech task failed: {error}"))
        .and_then(|result| result);
        let release = if let Some(taken) = taken {
            match self.give_back(taken, &paths).await {
                Ok(message) => {
                    self.state.lock().await.last_gpu_message = Some(message);
                    Ok(())
                }
                Err(error) => {
                    self.state.lock().await.last_gpu_message =
                        Some(format!("GPU lease release failed: {error}"));
                    Err(error)
                }
            }
        } else {
            Ok(())
        };
        let final_result = match (result, release) {
            (Ok((samples, rate)), Ok(())) => {
                finish_say(
                    &progress,
                    "complete",
                    None,
                    Some(format!("Saved {samples} samples at {rate} Hz.")),
                );
                return;
            }
            (Err(error), Ok(())) => (
                if cancel.is_cancelled() {
                    "cancelled"
                } else {
                    "failed"
                },
                error,
            ),
            (Ok(_), Err(error)) => (
                "failed",
                format!("WAV was written, but the GPU lease could not be returned: {error}"),
            ),
            (Err(error), Err(release_error)) => (
                "failed",
                format!("{error}; GPU lease release failed: {release_error}"),
            ),
        };
        finish_say(&progress, final_result.0, Some(final_result.1), None);
    }
}
