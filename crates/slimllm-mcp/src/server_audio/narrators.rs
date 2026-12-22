//! Audio MCP runtime: saved books, narrators and model conversion.

use super::*;

impl AudioRuntime {
    pub(crate) async fn books(
        &self,
        config: &Config,
        paths: &AppPaths,
    ) -> Result<Vec<SavedBook>, String> {
        let directory = config.audio.resolve_books_dir(paths.data_dir());
        list_books(&directory).map_err(|error| error.to_string())
    }

    /// Saves each installed model's own voices as narrators, once (a deleted one stays deleted).
    pub(crate) async fn seed_builtin_narrators(&self, config: &Config, paths: &AppPaths) {
        let Ok(store) = self.narrator_store(paths.data_dir()).await else {
            return;
        };
        let models = self.models(config);
        if let Ok(mut store) = store.write() {
            let _ = slimllm_audio::builtin::seed_builtin_narrators(
                paths.data_dir(),
                &mut store,
                &models,
            );
        }
    }

    pub(crate) async fn narrators(&self, paths: &AppPaths) -> Result<Vec<Narrator>, String> {
        let store = self.narrator_store(paths.data_dir()).await?;
        let items = store
            .read()
            .map_err(|_| "The narrator store is locked.".to_owned())?
            .narrators()
            .to_vec();
        Ok(items)
    }

    pub(crate) async fn add_preset_narrator(
        &self,
        config: &Config,
        paths: &AppPaths,
        name: &str,
        model_id: &str,
        voice: &str,
    ) -> Result<(), String> {
        self.finish_terminal(paths).await;
        let model = self
            .models(config)
            .into_iter()
            .find(|model| model.id == model_id)
            .ok_or_else(|| format!("Audio model '{model_id}' is not ready."))?;
        let store = self.narrator_store(paths.data_dir()).await?;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        store
            .write()
            .map_err(|_| "The narrator store is locked.".to_owned())?
            .add_from_preset(name, &model.engine, voice)
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn add_clip_narrator(
        &self,
        config: &Config,
        paths: &AppPaths,
        name: &str,
        model_id: &str,
        clip: &Path,
        clone_mode: Option<&str>,
    ) -> Result<(), String> {
        self.finish_terminal(paths).await;
        let mode = parse_clone_mode(clone_mode)?;
        let model = self
            .models(config)
            .into_iter()
            .find(|model| model.id == model_id)
            .ok_or_else(|| format!("Audio model '{model_id}' is not ready."))?;
        let store = self.narrator_store(paths.data_dir()).await?;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        store
            .write()
            .map_err(|_| "The narrator store is locked.".to_owned())?
            .add_from_clip_mode(name, &model.engine, clip, mode)
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn add_prompt_narrator(
        &self,
        config: &Config,
        paths: &AppPaths,
        name: &str,
        model_id: &str,
        prompt: &Path,
    ) -> Result<(), String> {
        self.finish_terminal(paths).await;
        let model = self
            .models(config)
            .into_iter()
            .find(|model| model.id == model_id)
            .ok_or_else(|| format!("Audio model '{model_id}' is not ready."))?;
        let store = self.narrator_store(paths.data_dir()).await?;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        store
            .write()
            .map_err(|_| "The narrator store is locked.".to_owned())?
            .add_from_prompt(name, &model.engine, prompt)
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn update_narrator(
        &self,
        config: &Config,
        paths: &AppPaths,
        params: AudioUpdateNarratorParams,
    ) -> Result<Value, String> {
        self.finish_terminal(paths).await;
        if params.clear_style.unwrap_or(false) && params.style.is_some() {
            return Err("Set either style or clear_style, not both.".into());
        }
        let preset = match (&params.model, &params.preset) {
            (Some(model_id), Some(preset)) => {
                if preset.trim().is_empty() || preset.chars().any(char::is_control) {
                    return Err("Enter a valid preset voice name.".into());
                }
                let model = self
                    .models(config)
                    .into_iter()
                    .find(|model| model.id == model_id.as_str())
                    .ok_or_else(|| format!("Audio model '{model_id}' is not ready."))?;
                Some((model.engine, preset.clone()))
            }
            (None, None) => None,
            _ => return Err("Changing a preset voice requires both model and preset.".into()),
        };
        let clone_mode = params
            .clone_mode
            .as_deref()
            .map(|mode| parse_clone_mode(Some(mode)))
            .transpose()?;
        let accent = params.accent.as_deref().map(parse_accent_tag).transpose()?;
        let gender = params.gender.as_deref().map(parse_gender_tag).transpose()?;
        let store = self.narrator_store(paths.data_dir()).await?;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let (updated, changes) = {
            let mut store = store
                .write()
                .map_err(|_| "The narrator store is locked.".to_owned())?;
            let mut updated = store
                .get(&params.old_name)
                .cloned()
                .ok_or_else(|| format!("Narrator '{}' was not found.", params.old_name))?;
            if let Some(name) = params.name {
                updated.name = name;
            }
            if let Some((engine, voice)) = preset {
                updated.engine = engine;
                updated.voice = VoiceRef::Preset(voice);
            }
            if let Some(mode) = clone_mode {
                let VoiceRef::Clip { wav, transcript } = &mut updated.voice else {
                    return Err("clone_mode applies only to clip narrators.".into());
                };
                *transcript = slimllm_audio::narrators::clip_transcript_for_mode(wav, mode)
                    .map_err(|error| error.to_string())?;
            }
            if let Some(speed) = params.speed {
                updated.speed = speed;
            }
            if let Some(pitch) = params.pitch_semitones {
                updated.pitch_semitones = pitch;
            }
            if let Some(style) = params.style {
                updated.style = (!style.trim().is_empty()).then_some(style);
            } else if params.clear_style.unwrap_or(false) {
                updated.style = None;
            }
            if let Some(color) = params.color {
                updated.color = color;
            }
            if let Some(accent) = accent {
                updated.accent = accent;
            }
            if let Some(gender) = gender {
                updated.gender = gender;
            }
            let changes = store
                .update(&params.old_name, updated.clone())
                .map_err(|error| error.to_string())?;
            (updated, changes)
        };
        let mut renamed_lines = 0;
        let mut stale_lines = 0;
        if let Some(session) = &state.session {
            let mut session = session
                .lock()
                .map_err(|_| "The Audio book is locked.".to_owned())?;
            if changes.renamed {
                renamed_lines = session
                    .rename_narrator(&params.old_name, &updated.name)
                    .map_err(|error| error.to_string())?;
            }
            if changes.synthesis_changed {
                stale_lines = session
                    .mark_narrator_stale(&updated.name)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(json!({
            "name": updated.name,
            "renamed": changes.renamed,
            "synthesis_changed": changes.synthesis_changed,
            "renamed_lines": renamed_lines,
            "stale_lines": stale_lines,
            "speed": updated.speed,
            "pitch_semitones": updated.pitch_semitones,
        }))
    }

    pub(crate) async fn delete_narrator(
        &self,
        paths: &AppPaths,
        name: &str,
    ) -> Result<usize, String> {
        self.finish_terminal(paths).await;
        let store = self.narrator_store(paths.data_dir()).await?;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        if store
            .read()
            .map_err(|_| "The narrator store is locked.".to_owned())?
            .get(name)
            .is_none()
        {
            return Err(format!("Narrator '{name}' was not found."));
        }
        let changed = if let Some(session) = &state.session {
            session
                .lock()
                .map_err(|_| "The Audio book is locked.".to_owned())?
                .delete_narrator(name)
                .map_err(|error| error.to_string())?
        } else {
            0
        };
        store
            .write()
            .map_err(|_| "The narrator store is locked.".to_owned())?
            .delete(name)
            .map_err(|error| error.to_string())?;
        Ok(changed)
    }

    pub(crate) async fn convert_models(
        &self,
        config: &Config,
        paths: &AppPaths,
        source: PathBuf,
    ) -> Result<Value, String> {
        let models_dir = config.audio.resolve_models_dir(paths.install_dir());
        {
            let mut state = self.state.lock().await;
            if state.starting
                || state.worker.as_ref().is_some_and(WorkerHandle::is_busy)
                || state.export.is_some()
                || say_is_active(&state)
            {
                return Err("Wait for active Audio generation or export to finish before converting models.".into());
            }
            state.starting = true;
            state.generation = GenerationStatus {
                active: true,
                state: "converting models".into(),
                ..GenerationStatus::default()
            };
        }

        let runtime = self.clone();
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let conversion = tokio::task::spawn_blocking(move || {
                let outcomes = slimllm_audio::convert::convert_path(&source, &models_dir)
                    .map_err(|error| error.to_string())?;
                let total = outcomes.len();
                let mut converted = 0;
                let mut failed_paths = Vec::new();
                let files = outcomes
                    .into_iter()
                    .map(|outcome| match outcome.result {
                        Ok(report) => {
                            converted += 1;
                            json!({
                                "source": report.source,
                                "output": report.output,
                                "metadata": report.metadata,
                                "tensors": report.tensors,
                                "already_done": report.already_done,
                                "ok": true,
                            })
                        }
                        Err(error) => {
                            failed_paths.push(outcome.source.display().to_string());
                            json!({
                                "source": outcome.source,
                                "ok": false,
                                "error": error.to_string(),
                            })
                        }
                    })
                    .collect::<Vec<_>>();
                let failed = failed_paths.len();
                Ok::<_, String>((
                    json!({
                        "files": files,
                        "converted": converted,
                        "failed": failed,
                        "output_dir": models_dir.join(slimllm_audio::convert::CONVERTED_DIR),
                    }),
                    converted,
                    total,
                    failed_paths,
                ))
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
            {
                let mut state = runtime.state.lock().await;
                state.starting = false;
                state.generation.active = false;
                match &conversion {
                    Ok((_, converted, total, failed)) => {
                        state.generation.state = "complete".into();
                        state.generation.done = *converted;
                        state.generation.total = *total;
                        state.generation.failed = failed.clone();
                        state.generation.error = (!failed.is_empty())
                            .then(|| format!("{} file(s) could not be converted.", failed.len()));
                    }
                    Err(error) => {
                        state.generation.state = "failed".into();
                        state.generation.error = Some(error.clone());
                    }
                }
            }
            let _ = result_tx.send(conversion.map(|(value, _, _, _)| value));
        });
        result_rx
            .await
            .map_err(|_| "Audio conversion ended without a result.".to_owned())?
    }
}
