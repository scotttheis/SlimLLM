//! Background narrator-store updates and native clip/prompt pickers.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use slimllm_audio::narrators::{Narrator, NarratorStore};
use slimllm_audio::session::Session;

use super::AudioBackend;
use crate::audio_narr::{NarratorAction, NarratorReply};
use crate::audio_state::AudioReply;
use crate::state::{GuiState, Reply};

impl AudioBackend {
    pub(super) fn perform_narrator(&self, state: &mut GuiState, action: NarratorAction) {
        if let Some(error) = self.narrator_load_error.as_ref() {
            state.audio.busy = false;
            state.audio.narrators.message = Some(error.clone());
            return;
        }
        state.audio.busy = true;
        let store = Arc::clone(&self.narrator_store);
        let session = state.audio.book.session_handle();
        let tx = self.tx.clone();
        let start = self.paths.data_dir().to_path_buf();
        let selected = state.audio.narrators.selected.clone();
        self.rt.spawn_blocking(move || {
            let (selected, result) = run(store.as_ref(), session, start, selected, action);
            tx.send(
                0,
                Reply::Audio(AudioReply::Narrators(NarratorReply::Changed {
                    narrators: snapshot(store.as_ref()),
                    selected,
                    error: result.err(),
                })),
            );
        });
    }
}

fn run(
    store: &RwLock<NarratorStore>,
    session: Option<Arc<std::sync::Mutex<Session>>>,
    start: PathBuf,
    current_selection: Option<String>,
    action: NarratorAction,
) -> (Option<String>, Result<(), String>) {
    match action {
        NarratorAction::AddPreset {
            name,
            engine,
            preset,
        } => {
            let result = edit_store(store, |store| {
                store
                    .add_from_preset(&name, &engine, &preset)
                    .map_err(|error| plain_error(&error.to_string()))
            });
            (Some(name), result)
        }
        NarratorAction::PickClip { name, engine } => {
            let Some(path) = crate::folder_dialog::pick_open_file(&start, &["wav"]) else {
                return (current_selection, Ok(()));
            };
            let result = add_clip(store, &name, &engine, &path);
            (Some(name), result)
        }
        NarratorAction::AddClip { name, engine, path } => {
            let result = add_clip(store, &name, &engine, &path);
            (Some(name), result)
        }
        NarratorAction::PickPrompt { name, engine } => {
            let Some(path) = crate::folder_dialog::pick_open_file(&start, &["safetensors"]) else {
                return (current_selection, Ok(()));
            };
            let result = add_prompt(store, &name, &engine, &path);
            (Some(name), result)
        }
        NarratorAction::AddPrompt { name, engine, path } => {
            let result = add_prompt(store, &name, &engine, &path);
            (Some(name), result)
        }
        NarratorAction::Update { old_name, narrator } => {
            let new_name = narrator.name.clone();
            let result = update(store, session, &old_name, narrator);
            (Some(new_name), result)
        }
        NarratorAction::Delete { name } => {
            let result = delete(store, session, &name);
            (None, result)
        }
    }
}

fn add_clip(
    store: &RwLock<NarratorStore>,
    name: &str,
    engine: &str,
    path: &Path,
) -> Result<(), String> {
    edit_store(store, |store| {
        store
            .add_from_clip(name, engine, path)
            .map_err(|error| plain_error(&error.to_string()))
    })
}

fn add_prompt(
    store: &RwLock<NarratorStore>,
    name: &str,
    engine: &str,
    path: &Path,
) -> Result<(), String> {
    edit_store(store, |store| {
        store
            .add_from_prompt(name, engine, path)
            .map_err(|error| plain_error(&error.to_string()))
    })
}

fn update(
    store: &RwLock<NarratorStore>,
    session: Option<Arc<std::sync::Mutex<Session>>>,
    old_name: &str,
    narrator: Narrator,
) -> Result<(), String> {
    let changes = {
        let mut store = store
            .write()
            .map_err(|_| "The narrator store lock is poisoned.".to_owned())?;
        store
            .update(old_name, narrator.clone())
            .map_err(|error| plain_error(&error.to_string()))?
    };
    if !changes.renamed && !changes.synthesis_changed {
        return Ok(());
    }
    let Some(session) = session else {
        return Ok(());
    };
    let mut session = session
        .lock()
        .map_err(|_| "The book lock is poisoned.".to_owned())?;
    if changes.renamed {
        session
            .rename_narrator(old_name, &narrator.name)
            .map_err(|error| error.to_string())?;
    }
    if changes.synthesis_changed {
        session
            .mark_narrator_stale(&narrator.name)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn delete(
    store: &RwLock<NarratorStore>,
    session: Option<Arc<std::sync::Mutex<Session>>>,
    name: &str,
) -> Result<(), String> {
    if let Some(session) = session {
        session
            .lock()
            .map_err(|_| "The book lock is poisoned.".to_owned())?
            .delete_narrator(name)
            .map_err(|error| error.to_string())?;
    }
    store
        .write()
        .map_err(|_| "The narrator store lock is poisoned.".to_owned())?
        .delete(name)
        .map(|_| ())
        .map_err(|error| plain_error(&error.to_string()))
}

fn edit_store(
    store: &RwLock<NarratorStore>,
    edit: impl FnOnce(&mut NarratorStore) -> Result<(), String>,
) -> Result<(), String> {
    let mut store = store
        .write()
        .map_err(|_| "The narrator store lock is poisoned.".to_owned())?;
    edit(&mut store)
}

fn snapshot(store: &RwLock<NarratorStore>) -> Vec<Narrator> {
    match store.read() {
        Ok(store) => store.narrators().to_vec(),
        Err(error) => {
            tracing::error!("narrator store lock is poisoned: {error}");
            Vec::new()
        }
    }
}

fn plain_error(message: &str) -> String {
    if message.contains("at least 3 seconds") {
        "Reference clips must be at least 3 seconds long.".into()
    } else {
        match message.lines().next() {
            Some(first_line) => first_line.to_owned(),
            None => message.to_owned(),
        }
    }
}

#[cfg(test)]
#[path = "audio_narr_backend_tests.rs"]
mod tests;
