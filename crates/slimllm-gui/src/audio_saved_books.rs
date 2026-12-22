//! Saved-book state, path-taking requests and helpers for private working copies.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use slimllm_audio::session::Session;
use slimllm_core::audio_config::AudioConfig;

use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::audio_state::{AudioAction, AudioState};
use crate::state::Action;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedBookAction {
    Save,
    OpenDialog,
    OpenPath(PathBuf),
}

pub enum SavedBookReply {
    Saved(Result<PathBuf, String>),
    Opened(Result<Session, String>),
    Cancelled,
}

impl fmt::Debug for SavedBookReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Saved(result) => formatter.debug_tuple("Saved").field(result).finish(),
            Self::Opened(Ok(session)) => formatter
                .debug_struct("Opened")
                .field("book", &session.book().name)
                .field("lines", &session.book().lines.len())
                .finish(),
            Self::Opened(Err(error)) => formatter.debug_tuple("Opened").field(error).finish(),
            Self::Cancelled => formatter.write_str("Cancelled"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioSavedBooksState {
    pub busy: bool,
    pub message: Option<String>,
    open_dialog_pending: bool,
}

impl AudioSavedBooksState {
    pub fn request_save(
        &mut self,
        has_book: bool,
        blocked_message: Option<&str>,
    ) -> Option<SavedBookAction> {
        if self.refuse_if_blocked(blocked_message) {
            return None;
        }
        if !has_book {
            self.message = Some("Open a book first.".into());
            return None;
        }
        self.busy = true;
        self.open_dialog_pending = false;
        self.message = None;
        Some(SavedBookAction::Save)
    }

    /// State-only Ctrl+S handler. The caller passes the key and modifier state from egui.
    pub fn ctrl_s_pressed(
        &mut self,
        control: bool,
        key_s: bool,
        has_book: bool,
        blocked_message: Option<&str>,
    ) -> Option<SavedBookAction> {
        if control && key_s {
            self.request_save(has_book, blocked_message)
        } else {
            None
        }
    }

    pub fn request_open_dialog(
        &mut self,
        blocked_message: Option<&str>,
    ) -> Option<SavedBookAction> {
        if self.refuse_if_blocked(blocked_message) {
            return None;
        }
        self.busy = true;
        self.open_dialog_pending = true;
        self.message = None;
        Some(SavedBookAction::OpenDialog)
    }

    /// Headless callers pass the chosen folder or its `book.json` path directly.
    pub fn request_open_path(
        &mut self,
        path: PathBuf,
        blocked_message: Option<&str>,
    ) -> Option<SavedBookAction> {
        if let Some(message) = blocked_message {
            self.message = Some(message.to_owned());
            if self.open_dialog_pending {
                self.busy = false;
                self.open_dialog_pending = false;
            }
            return None;
        }
        if self.busy && !self.open_dialog_pending {
            self.message = Some("Wait for the current Audio operation".into());
            return None;
        }
        self.busy = true;
        self.open_dialog_pending = false;
        self.message = None;
        Some(SavedBookAction::OpenPath(path))
    }

    /// Handle a backend reply. A successful open returns the new working Session for install.
    pub fn on_reply(&mut self, reply: SavedBookReply) -> Option<Session> {
        self.busy = false;
        self.open_dialog_pending = false;
        match reply {
            SavedBookReply::Saved(Ok(path)) => {
                self.message = Some(format!("Saved book to {}.", path.display()));
                None
            }
            SavedBookReply::Saved(Err(error)) | SavedBookReply::Opened(Err(error)) => {
                self.message = Some(error);
                None
            }
            SavedBookReply::Opened(Ok(session)) => {
                self.message = Some(format!("Opened '{}'.", session.book().name));
                Some(session)
            }
            SavedBookReply::Cancelled => {
                self.message = Some("Open cancelled.".into());
                None
            }
        }
    }

    fn refuse_if_blocked(&mut self, blocked_message: Option<&str>) -> bool {
        let reason =
            blocked_message.or_else(|| self.busy.then_some("Wait for the current Audio operation"));
        if let Some(reason) = reason {
            self.message = Some(reason.to_owned());
            true
        } else {
            false
        }
    }
}

impl AudioState {
    pub fn request_save_book(&mut self) -> Option<Action> {
        let blocked = self.busy.then_some("Wait for the current Audio operation");
        let action = self
            .saved_books
            .request_save(self.book.session.is_some(), blocked)?;
        self.dispatch_saved_book_action(action)
    }

    pub fn request_open_saved_dialog(&mut self) -> Option<Action> {
        let blocked = blocked_reason(self, GuardedOperation::OpenSavedBook);
        let action = self.saved_books.request_open_dialog(blocked)?;
        self.dispatch_saved_book_action(action)
    }

    pub fn request_open_saved_path(&mut self, path: PathBuf) -> Option<Action> {
        let blocked = blocked_reason(self, GuardedOperation::OpenSavedBook);
        let action = self.saved_books.request_open_path(path, blocked)?;
        self.dispatch_saved_book_action(action)
    }

    pub fn handle_save_shortcut(&mut self, control: bool, key_s: bool) -> Option<Action> {
        let blocked = self.busy.then_some("Wait for the current Audio operation");
        let action = self.saved_books.ctrl_s_pressed(
            control,
            key_s,
            self.book.session.is_some(),
            blocked,
        )?;
        self.dispatch_saved_book_action(action)
    }

    pub(crate) fn dispatch_saved_book_action(&mut self, action: SavedBookAction) -> Option<Action> {
        let blocked = match &action {
            SavedBookAction::Save => self.busy.then_some("Wait for the current Audio operation"),
            SavedBookAction::OpenDialog | SavedBookAction::OpenPath(_) => {
                blocked_reason(self, GuardedOperation::OpenSavedBook)
            }
        };
        if let Some(reason) = blocked {
            self.saved_books.busy = false;
            self.saved_books.message = Some(reason.into());
            return None;
        }
        self.busy = true;
        Some(Action::Audio(AudioAction::SavedBook(action)))
    }
}

/// Save the session into `[audio] books_dir/<book name>` or the default books folder.
pub fn save_session(
    session: &Session,
    data_dir: &Path,
    config: &AudioConfig,
) -> Result<PathBuf, String> {
    session
        .save(data_dir, config)
        .map_err(|error| error.to_string())
}

/// Lock the live session briefly and save its current working copy.
pub fn save_locked_session(
    session: &Arc<Mutex<Session>>,
    data_dir: &Path,
    config: &AudioConfig,
) -> Result<PathBuf, String> {
    let session = session
        .lock()
        .map_err(|_| "The book lock is poisoned.".to_owned())?;
    save_session(&session, data_dir, config)
}

/// Open a saved book as a private Session copy; a picker may return its manifest path.
pub fn open_saved_session(selected_path: &Path) -> Result<Session, String> {
    Session::open(&saved_book_folder(selected_path)).map_err(|error| error.to_string())
}

fn saved_book_folder(selected_path: &Path) -> PathBuf {
    let is_manifest = selected_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("book.json"));
    if is_manifest {
        match selected_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            Some(parent) => parent.to_path_buf(),
            None => PathBuf::from("."),
        }
    } else {
        selected_path.to_path_buf()
    }
}

#[cfg(test)]
#[path = "audio_saved_books_tests.rs"]
mod tests;
