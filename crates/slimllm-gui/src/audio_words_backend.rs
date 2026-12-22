//! File and session work for Word Replacer actions.

use std::path::Path;
use std::sync::{Arc, Mutex};

use slimllm_audio::session::Session;
use slimllm_audio::words::{self, WordRule};

use super::AudioBackend;
use crate::audio_state::AudioReply;
use crate::audio_words::{WordAction, WordReply, apply_rules_to_session};
use crate::state::{GuiState, Reply};

impl AudioBackend {
    pub(super) fn perform_words(&self, state: &mut GuiState, action: WordAction) {
        let reason = if state.audio.generating || state.audio.generation.worker_active() {
            Some("Stop generation first")
        } else if state.audio.generation.exporting() {
            Some("Wait for export to finish")
        } else {
            None
        };
        if let Some(reason) = reason {
            state.audio.words.message = Some(reason.into());
            return;
        }
        state.audio.busy = true;
        let data_dir = self.paths.data_dir().to_path_buf();
        let session = state.audio.book.session_handle();
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let reply = apply_action(&data_dir, session, action);
            tx.send(0, Reply::Audio(AudioReply::Words(reply)));
        });
    }
}

fn apply_action(
    data_dir: &Path,
    session: Option<Arc<Mutex<Session>>>,
    action: WordAction,
) -> WordReply {
    match action {
        WordAction::ListNames => {
            WordReply::ListNames(words::list_names(data_dir).map_err(|error| error.to_string()))
        }
        WordAction::LoadList(name) => WordReply::ListLoaded {
            result: words::load_list(data_dir, &name).map_err(|error| error.to_string()),
            name,
        },
        WordAction::SaveList { name, rules } => {
            let result = words::save_list(data_dir, &name, &rules)
                .and_then(|()| words::list_names(data_dir))
                .map_err(|error| error.to_string());
            WordReply::ListSaved { name, result }
        }
        WordAction::Apply { rules } => WordReply::Applied(apply_session(session, &rules)),
    }
}

fn apply_session(
    session: Option<Arc<Mutex<Session>>>,
    rules: &[WordRule],
) -> Result<Vec<String>, String> {
    let Some(session) = session else {
        return Err("Open a book first.".into());
    };
    let mut session = session
        .lock()
        .map_err(|_| "The book lock is poisoned.".to_owned())?;
    apply_rules_to_session(&mut session, rules)
}

#[cfg(test)]
#[path = "audio_words_backend_tests.rs"]
mod tests;
