//! How the window state takes the Audio backend's answers.

use super::*;

impl GuiState {
    pub fn select_tool(&mut self, tool: Tool) {
        #[cfg(feature = "audio")]
        if tool == Tool::Audio && !self.audio.enabled {
            return;
        }
        self.tool = tool;
    }

    pub fn chat_lease_reason(&self) -> Option<String> {
        self.audio.chat_lease_reason()
    }

    pub fn on_audio_reply(&mut self, reply: AudioReply) {
        let lease = match &reply {
            AudioReply::Generation(_)
            | AudioReply::Narrators(_)
            | AudioReply::Words(_)
            | AudioReply::SavedBook(_)
            | AudioReply::Picker(_) => self.audio.lease.clone(),
            AudioReply::LeaseChecked(lease)
            | AudioReply::Loaded { lease, .. }
            | AudioReply::Unloaded { lease, .. }
            | AudioReply::Released { lease, .. } => lease.clone(),
        };
        if self.audio.lease.is_none() && lease.is_some() {
            self.audio.previous_models = self
                .model_list
                .models
                .iter()
                .filter(|model| matches!(model.status.as_deref(), Some("loaded" | "loading")))
                .map(|model| model.id.clone())
                .collect();
        }
        self.audio.lease = lease;
        match reply {
            AudioReply::Generation(reply) => self.on_audio_gen_reply(reply),
            AudioReply::Picker(reply) => self.apply_picker_reply(reply),
            AudioReply::Narrators(reply) => {
                self.audio.busy = false;
                self.audio.narrators.on_reply(reply);
            }
            AudioReply::Words(reply) => {
                self.audio.busy = false;
                self.audio.words.on_reply(reply);
                for id in self.audio.words.changed_line_ids.clone() {
                    self.audio.book.refresh_worker_line(&id);
                }
            }
            AudioReply::SavedBook(reply) => {
                self.audio.busy = false;
                let opened = self.audio.saved_books.on_reply(reply);
                if let Some(session) = opened {
                    if let Some(reason) = crate::audio_guard::replace_book_blocked(&self.audio) {
                        drop(session);
                        self.audio.saved_books.message =
                            Some(format!("{reason}; the saved book was not opened."));
                    } else {
                        self.audio.book.install_session(session);
                        self.audio.words.changed_line_ids.clear();
                    }
                }
                self.audio.book.message = self.audio.saved_books.message.clone();
            }
            AudioReply::LeaseChecked(_) => {}
            AudioReply::Loaded {
                model,
                device,
                result,
                engine,
                presets,
                vram_before_mb,
                vram_free_mb,
                vram_after_mb,
                previous_models,
                ..
            } => {
                self.audio.busy = false;
                self.audio.model_op = None;
                self.audio.device = device;
                self.audio.vram_before_mb = vram_before_mb;
                self.audio.vram_free_mb = vram_free_mb;
                self.audio.vram_after_mb = vram_after_mb;
                if !previous_models.is_empty() {
                    self.audio.previous_models = previous_models;
                }
                match result {
                    Ok(()) => {
                        self.audio.loaded_model = Some(model);
                        self.audio.narrators.set_engine(Some(engine), presets);
                        self.audio.error = None;
                    }
                    Err(error) => {
                        self.audio.loaded_model = None;
                        self.audio.narrators.set_engine(None, Vec::new());
                        tracing::error!(action = "load speech model", "desktop app: {error}");
                        self.audio.error = Some(error);
                    }
                }
            }
            AudioReply::Unloaded { result, .. } => {
                self.audio.busy = false;
                self.audio.model_op = None;
                self.audio.just_unloaded = self.audio.loaded_model.take();
                self.audio.narrators.set_engine(None, Vec::new());
                match result {
                    Ok(report) => {
                        self.audio.previous_models = report.previous_models;
                        self.audio.vram_after_mb = report.vram_after_mb;
                        self.audio.error = None;
                    }
                    Err(error) => {
                        tracing::error!(action = "free the GPU", "desktop app: {error}");
                        self.audio.error = Some(error);
                    }
                }
            }
            AudioReply::Released {
                result,
                preserve_loaded_model,
                ..
            } => {
                self.audio.busy = false;
                self.audio.model_op = None;
                if !preserve_loaded_model {
                    self.audio.loaded_model = None;
                    self.audio.narrators.set_engine(None, Vec::new());
                }
                match result {
                    Ok(report) => {
                        self.audio.previous_models = report.previous_models;
                        self.audio.vram_after_mb = report.vram_after_mb;
                        self.audio.error = None;
                    }
                    Err(error) => {
                        tracing::error!(action = "free the GPU", "desktop app: {error}");
                        self.audio.error = Some(error);
                    }
                }
            }
        }
        if self.audio.lease.is_none() {
            for model in &self.audio.previous_models {
                if let Some(entry) = self.model_list.models.iter_mut().find(|m| &m.id == model) {
                    entry.status = Some("unloaded".into());
                }
                if self.settings.model.as_deref() == Some(model.as_str()) {
                    self.model_status = Some("unloaded".into());
                }
            }
        }
    }
}
