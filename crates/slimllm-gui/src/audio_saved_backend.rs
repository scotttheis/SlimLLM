//! Background save/open operations for working Audio book copies.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slimllm_audio::session::Session;

use super::AudioBackend;
use crate::audio_saved_books::{
    SavedBookAction, SavedBookReply, open_saved_session, save_locked_session,
};
use crate::audio_state::AudioReply;
use crate::state::{GuiState, Reply};

impl AudioBackend {
    pub(super) fn perform_saved_book(&self, state: &mut GuiState, action: SavedBookAction) {
        if matches!(
            &action,
            SavedBookAction::OpenDialog | SavedBookAction::OpenPath(_)
        ) && let Some(reason) = open_blocked_reason(state)
        {
            state.audio.busy = false;
            state.audio.saved_books.busy = false;
            state.audio.saved_books.message = Some(reason.into());
            return;
        }
        let session = state.audio.book.session_handle();
        let data_dir = self.paths.data_dir().to_path_buf();
        let config = self.config.clone();
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let reply = perform(action, session, data_dir, config);
            tx.send(0, Reply::Audio(AudioReply::SavedBook(reply)));
        });
    }
}

fn open_blocked_reason(state: &GuiState) -> Option<&'static str> {
    if state.audio.generating || state.audio.generation.worker_active() {
        Some("Stop generation first")
    } else if state.audio.generation.exporting() {
        Some("Wait for export to finish")
    } else {
        None
    }
}

fn perform(
    action: SavedBookAction,
    session: Option<Arc<Mutex<Session>>>,
    data_dir: PathBuf,
    config: slimllm_core::audio_config::AudioConfig,
) -> SavedBookReply {
    match action {
        SavedBookAction::Save => match session {
            Some(session) => {
                SavedBookReply::Saved(save_locked_session(&session, &data_dir, &config))
            }
            None => SavedBookReply::Saved(Err("Open a book first.".into())),
        },
        SavedBookAction::OpenDialog => {
            let start = config.resolve_books_dir(&data_dir);
            match crate::folder_dialog::pick_open_file(&start, &["json"]) {
                Some(path) => {
                    SavedBookReply::Opened(open_saved_session(&path).map_err(|error| error.clone()))
                }
                None => SavedBookReply::Cancelled,
            }
        }
        SavedBookAction::OpenPath(path) => {
            SavedBookReply::Opened(open_saved_session(&path).map_err(|error| error.clone()))
        }
    }
}

#[cfg(test)]
#[path = "audio_saved_backend_tests.rs"]
mod tests;
