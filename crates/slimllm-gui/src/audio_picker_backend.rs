//! The picker's work (task 9.18): downloads on the app runtime with throttled progress, the
//! token file, "Add my own model", and opening a model's Hugging Face page.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use slimllm_audio::download::Progress;
use slimllm_audio::traits::Cancel;
use slimllm_audio::{AudioError, hf_token, install, own_models};

use super::AudioBackend;
use crate::audio_picker::{PickerAction, PickerReply};
use crate::audio_state::AudioReply;
use crate::open_page::open_page;
use crate::state::{GuiState, Reply};

impl AudioBackend {
    /// Fills the picker when the window opens.
    pub(super) fn refresh_picker(&self, state: &mut GuiState) {
        let picker = &mut state.audio.picker;
        picker.catalog = install::catalog(&self.models_dir(), self.paths.data_dir());
        picker.has_token = hf_token::load(self.paths.data_dir()).is_some();
    }

    fn models_dir(&self) -> std::path::PathBuf {
        self.config.resolve_models_dir(self.paths.install_dir())
    }

    /// The fresh lists sent back after anything the picker changed.
    fn done(&self, message: Option<String>, needs_sign_in: Option<String>) -> PickerReply {
        ListSource::of(self).reply(message, needs_sign_in)
    }

    pub(super) fn perform_picker(&mut self, state: &mut GuiState, action: PickerAction) {
        let data_dir = self.paths.data_dir().to_path_buf();
        match action {
            PickerAction::Refresh => self.refresh_lists(),
            PickerAction::Download(id) => self.start_download(id),
            PickerAction::Cancel => {
                if let Some(cancel) = &self.download_cancel {
                    cancel.cancel();
                }
            }
            PickerAction::SaveToken(token) => {
                let message = match hf_token::save(&data_dir, &token) {
                    Ok(()) => "Token saved for gated models. Forget token deletes it.".to_owned(),
                    Err(error) => error.to_string(),
                };
                let reply = self.done(Some(message), None);
                state.apply_picker_reply(reply);
            }
            PickerAction::ForgetToken => {
                let message = match hf_token::forget(&data_dir) {
                    Ok(true) => "Token deleted.".to_owned(),
                    Ok(false) => "No token was saved.".to_owned(),
                    Err(error) => error.to_string(),
                };
                let reply = self.done(Some(message), None);
                state.apply_picker_reply(reply);
            }
            PickerAction::AddOwn => self.add_own(),
            PickerAction::OpenPage(url) => {
                if let Err(error) = open_page(&url) {
                    state.audio.picker.message = Some(error);
                }
            }
        }
    }

    fn start_download(&mut self, id: String) {
        let cancel = Cancel::new();
        self.download_cancel = Some(cancel.clone());
        let (tx, models_dir, data_dir) = (
            self.tx.clone(),
            self.models_dir(),
            self.paths.data_dir().to_path_buf(),
        );
        let lists = ListSource::of(self);
        self.rt.spawn(async move {
            let last = Mutex::new(Instant::now() - Duration::from_secs(1));
            let progress_tx = tx.clone();
            let progress = move |p: Progress| {
                let mut last = last
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let finished = p.files_done == p.files_total;
                if finished || last.elapsed() >= Duration::from_millis(200) {
                    *last = Instant::now();
                    progress_tx.send(
                        0,
                        Reply::Audio(AudioReply::Picker(PickerReply::Progress(p))),
                    );
                }
            };
            let client = reqwest::Client::new();
            let result =
                install::install(&id, &models_dir, &data_dir, &client, &cancel, &progress).await;
            let (message, sign_in) = match result {
                Ok(()) => (
                    Some(format!("{id} is installed. Choose it and press Load.")),
                    None,
                ),
                Err(AudioError::Cancelled) => (
                    Some(
                        "Download stopped. Click the model again to continue where it left off."
                            .into(),
                    ),
                    None,
                ),
                Err(AudioError::NeedsSignIn(_)) => (
                    Some("This model needs a Hugging Face sign-in.".into()),
                    Some(id.clone()),
                ),
                Err(error) => (Some(error.to_string()), None),
            };
            tx.send(
                0,
                Reply::Audio(AudioReply::Picker(lists.reply(message, sign_in))),
            );
        });
    }

    fn refresh_lists(&self) {
        let (tx, lists) = (self.tx.clone(), ListSource::of(self));
        self.rt.spawn_blocking(move || {
            tx.send(0, Reply::Audio(AudioReply::Picker(lists.reply(None, None))));
        });
    }

    fn add_own(&self) {
        let (tx, data_dir) = (self.tx.clone(), self.paths.data_dir().to_path_buf());
        let lists = ListSource::of(self);
        self.rt.spawn_blocking(move || {
            let start = dirs_home();
            let Some(folder) = crate::folder_dialog::pick_folder(&start) else {
                return;
            };
            let message = match own_models::add(&data_dir, &folder, None) {
                Ok(model) => format!(
                    "Added {} ({}). Choose it and press Load.",
                    model.name, model.engine
                ),
                Err(error) => error.to_string(),
            };
            tx.send(
                0,
                Reply::Audio(AudioReply::Picker(lists.reply(Some(message), None))),
            );
        });
    }
}

/// What is needed to rebuild the lists on a worker thread.
struct ListSource {
    factory: std::sync::Arc<dyn slimllm_audio::EngineFactory>,
    config: slimllm_core::audio_config::AudioConfig,
    data_dir: std::path::PathBuf,
    install_dir: std::path::PathBuf,
}

impl ListSource {
    fn of(backend: &AudioBackend) -> Self {
        Self {
            factory: std::sync::Arc::clone(&backend.factory),
            config: backend.config.clone(),
            data_dir: backend.paths.data_dir().to_path_buf(),
            install_dir: backend.paths.install_dir().to_path_buf(),
        }
    }

    fn reply(&self, message: Option<String>, needs_sign_in: Option<String>) -> PickerReply {
        PickerReply::Done {
            message,
            needs_sign_in,
            catalog: install::catalog(
                &self.config.resolve_models_dir(&self.install_dir),
                &self.data_dir,
            ),
            installed: self.factory.installed(&self.config),
            has_token: hf_token::load(&self.data_dir).is_some(),
        }
    }
}

fn dirs_home() -> std::path::PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from)
}
