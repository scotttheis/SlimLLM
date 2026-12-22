//! Book state changes; the session handle is shared with the generation worker.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

use slimllm_audio::book::valid_book_name;
use slimllm_audio::session::Session;

use super::{AudioBookState, BookAction, BookClick, BookRow};
use crate::state::Action;

impl AudioBookState {
    #[must_use]
    pub fn book_name(&self) -> Option<&str> {
        self.session.as_ref().map(|_| self.book_name_saved.as_str())
    }

    pub(crate) fn session_handle(&self) -> Option<Arc<Mutex<Session>>> {
        self.session.clone()
    }

    pub fn begin_import(&mut self) {
        self.importing = true;
        self.message = Some("Importing book…".into());
    }

    pub fn request_import(&mut self, action: BookAction) -> Action {
        self.begin_import();
        Action::AudioBook(action)
    }

    pub fn finish_import(&mut self, result: Result<Session, String>) {
        self.importing = false;
        match result {
            Ok(session) => {
                let count = session.book().lines.len();
                self.install_session(session);
                self.message = Some(format!("Imported {count} lines."));
            }
            Err(error) => self.message = Some(error),
        }
    }

    pub fn cancel_import(&mut self) {
        self.importing = false;
        self.message = None;
    }

    pub fn install_session(&mut self, session: Session) {
        self.book_name_saved.clone_from(&session.book().name);
        self.book_name_text.clone_from(&session.book().name);
        self.pause_line_seconds = session.book().settings.pause_line_ms as f32 / 1_000.0;
        self.pause_sentence_seconds = session.book().settings.pause_sentence_ms as f32 / 1_000.0;
        self.rows = session
            .book()
            .lines
            .iter()
            .map(|line| BookRow {
                line_id: line.id.clone(),
                text: line.text.clone(),
                narrator: line.narrator.clone(),
                status: line.status,
            })
            .collect();
        self.session = Some(Arc::new(Mutex::new(session)));
        self.selection.clear();
        self.anchor = None;
        self.hovered_row = None;
        self.scroll_offset_y = 0.0;
        self.last_visible_rows = 0;
        self.last_visible_range = 0..0;
        self.clear_lines_confirmation = false;
        self.message = None;
        self.bump_row_version();
    }

    pub fn edit_book_name(&mut self, name: &str) {
        self.book_name_text = name.to_owned();
        if !valid_book_name(name) {
            self.message = Some("Invalid book name.".into());
            return;
        }
        let Some(handle) = self.session.as_ref() else {
            self.message = Some("Open a book first.".into());
            return;
        };
        match lock_session(handle)
            .and_then(|mut session| session.rename_book(name).map_err(|error| error.to_string()))
        {
            Ok(()) => {
                self.book_name_saved = name.to_owned();
                self.message = None;
            }
            Err(error) => self.message = Some(error),
        }
    }

    pub fn edit_line_text(&mut self, line_id: &str, text: &str) -> Result<(), String> {
        let Some(row) = self.rows.iter().find(|row| row.line_id == line_id) else {
            return Err("The line is no longer in this book.".into());
        };
        if row.text == text {
            return Ok(());
        }
        let Some(handle) = self.session.as_ref() else {
            return Err("Open a book first.".into());
        };
        if let Err(error) = lock_session(handle).and_then(|mut session| {
            session
                .edit_line_text(line_id, text)
                .map_err(|e| e.to_string())
        }) {
            self.message = Some(error.clone());
            return Err(error);
        }
        self.refresh_row(line_id);
        self.message = None;
        self.bump_row_version();
        Ok(())
    }

    pub fn pick_narrator(
        &mut self,
        picking_row: &str,
        narrator: Option<String>,
    ) -> Result<(), String> {
        if !self.rows.iter().any(|row| row.line_id == picking_row) {
            return Err("The line is no longer in this book.".into());
        }
        if self.selection.contains(picking_row) {
            self.set_narrators(narrator, |book, row| book.selection.contains(&row.line_id))
        } else {
            self.set_narrators(narrator, |_, row| row.line_id == picking_row)
        }
    }

    /// Gives `name` to the selected lines, or to every line when none is selected.
    pub fn assign_narrator(&mut self, name: &str) -> Result<(), String> {
        self.set_narrators(Some(name.to_owned()), |book, row| {
            book.selection.is_empty() || book.selection.contains(&row.line_id)
        })
    }

    fn set_narrators(
        &mut self,
        narrator: Option<String>,
        wanted: impl Fn(&Self, &BookRow) -> bool,
    ) -> Result<(), String> {
        let changed: HashSet<&str> = self
            .rows
            .iter()
            .filter(|row| row.narrator != narrator && wanted(self, row))
            .map(|row| row.line_id.as_str())
            .collect();
        if changed.is_empty() {
            self.message = None;
            return Ok(());
        }
        let result = match self.session.as_ref() {
            Some(handle) => lock_session(handle).and_then(|mut session| {
                session
                    .set_line_narrators(changed, narrator)
                    .map_err(|error| error.to_string())
            }),
            None => Err("Open a book first.".into()),
        };
        if let Err(error) = result {
            self.message = Some(error.clone());
            return Err(error);
        }
        self.refresh_all_rows();
        self.message = None;
        self.bump_row_version();
        Ok(())
    }

    pub fn set_pause_gaps_seconds(
        &mut self,
        line_seconds: f32,
        sentence_seconds: f32,
    ) -> Result<(), String> {
        if !line_seconds.is_finite() || !sentence_seconds.is_finite() {
            self.message = Some("Pause values must be finite numbers.".into());
            return Err("Pause values must be finite numbers.".into());
        }
        let line_seconds = clamp_pause(line_seconds);
        let sentence_seconds = clamp_pause(sentence_seconds);
        let Some(handle) = self.session.as_ref() else {
            self.message = Some("Open a book first.".into());
            return Err("Open a book first.".into());
        };
        let result = lock_session(handle).and_then(|mut session| {
            let mut settings = session.book().settings.clone();
            settings.pause_line_ms = (line_seconds * 1_000.0).round() as u32;
            settings.pause_sentence_ms = (sentence_seconds * 1_000.0).round() as u32;
            session
                .set_settings(settings)
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(()) => {
                self.pause_line_seconds = line_seconds;
                self.pause_sentence_seconds = sentence_seconds;
                self.message = None;
                Ok(())
            }
            Err(error) => {
                self.message = Some(error.clone());
                Err(error)
            }
        }
    }

    pub fn click_row(&mut self, line_id: &str, modifiers: BookClick) {
        let Some(clicked) = self.rows.iter().position(|row| row.line_id == line_id) else {
            return;
        };
        if modifiers.shift {
            let anchor_index = self
                .anchor
                .as_deref()
                .and_then(|anchor| self.rows.iter().position(|row| row.line_id == anchor))
                .unwrap_or(clicked);
            if self.anchor.is_none() {
                self.anchor = Some(line_id.to_owned());
            }
            self.selection = (anchor_index.min(clicked)..=anchor_index.max(clicked))
                .map(|index| self.rows[index].line_id.clone())
                .collect();
        } else if modifiers.ctrl {
            if !self.selection.insert(line_id.to_owned()) {
                self.selection.remove(line_id);
            }
        } else {
            self.selection.clear();
            self.selection.insert(line_id.to_owned());
            self.anchor = Some(line_id.to_owned());
        }
    }

    pub fn select_all(&mut self) {
        self.selection = self.rows.iter().map(|row| row.line_id.clone()).collect();
    }

    pub fn set_hovered_row(&mut self, row: Option<String>) {
        self.hovered_row = row.filter(|id| self.rows.iter().any(|line| line.line_id == *id));
    }

    pub fn request_clear_lines(&mut self) {
        self.clear_lines_confirmation = self.session.is_some();
    }

    pub fn cancel_clear_lines(&mut self) {
        self.clear_lines_confirmation = false;
    }

    pub fn confirm_clear_lines(&mut self) {
        if !self.clear_lines_confirmation {
            return;
        }
        self.session = None;
        self.rows.clear();
        self.book_name_text.clear();
        self.book_name_saved.clear();
        self.pause_line_seconds = 0.0;
        self.pause_sentence_seconds = 0.0;
        self.selection.clear();
        self.anchor = None;
        self.hovered_row = None;
        self.scroll_offset_y = 0.0;
        self.last_visible_rows = 0;
        self.last_visible_range = 0..0;
        self.clear_lines_confirmation = false;
        self.message = None;
        self.bump_row_version();
    }

    pub fn clear_narrators(&mut self) -> Result<usize, String> {
        let Some(handle) = self.session.as_ref() else {
            return Ok(0);
        };
        match lock_session(handle)
            .and_then(|mut session| session.clear_narrators().map_err(|error| error.to_string()))
        {
            Ok(changed) => {
                self.refresh_all_rows();
                if changed > 0 {
                    self.bump_row_version();
                }
                self.message = None;
                Ok(changed)
            }
            Err(error) => {
                self.message = Some(error.clone());
                Err(error)
            }
        }
    }

    pub fn clear_generated(&mut self, generating: bool) -> Result<usize, String> {
        if generating {
            self.message = Some("Stop generation first".into());
            return Err("Stop generation first".into());
        }
        let Some(handle) = self.session.as_ref() else {
            return Ok(0);
        };
        match lock_session(handle)
            .and_then(|mut session| session.clear_generated().map_err(|error| error.to_string()))
        {
            Ok(changed) => {
                self.refresh_all_rows();
                if changed > 0 {
                    self.bump_row_version();
                }
                self.message = None;
                Ok(changed)
            }
            Err(error) => {
                self.message = Some(error.clone());
                Err(error)
            }
        }
    }

    pub(crate) fn refresh_worker_line(&mut self, line_id: &str) {
        if self.refresh_row(line_id) {
            self.bump_row_version();
        }
    }

    fn refresh_row(&mut self, line_id: &str) -> bool {
        let source = self
            .session
            .as_ref()
            .and_then(|handle| lock_session(handle).ok())
            .and_then(|session| {
                session
                    .book()
                    .lines
                    .iter()
                    .find(|line| line.id == line_id)
                    .map(|line| (line.text.clone(), line.narrator.clone(), line.status))
            });
        let Some((text, narrator, status)) = source else {
            return false;
        };
        let Some(row) = self.rows.iter_mut().find(|row| row.line_id == line_id) else {
            return false;
        };
        let changed = row.text != text || row.narrator != narrator || row.status != status;
        row.text = text;
        row.narrator = narrator;
        row.status = status;
        changed
    }

    fn refresh_all_rows(&mut self) {
        let source = self
            .session
            .as_ref()
            .and_then(|handle| lock_session(handle).ok())
            .map(|session| {
                session
                    .book()
                    .lines
                    .iter()
                    .map(|line| {
                        (
                            line.id.clone(),
                            line.text.clone(),
                            line.narrator.clone(),
                            line.status,
                        )
                    })
                    .collect::<Vec<_>>()
            });
        let Some(source) = source else {
            return;
        };
        for (row, (id, text, narrator, status)) in self.rows.iter_mut().zip(source) {
            if row.line_id == id {
                row.text = text;
                row.narrator = narrator;
                row.status = status;
            }
        }
    }

    fn bump_row_version(&mut self) {
        self.row_version = self.row_version.saturating_add(1);
    }
}

fn lock_session(handle: &Arc<Mutex<Session>>) -> Result<MutexGuard<'_, Session>, String> {
    handle
        .lock()
        .map_err(|_| "The book lock is poisoned.".to_owned())
}

fn clamp_pause(seconds: f32) -> f32 {
    (seconds.clamp(0.0, 5.0) * 10.0).round() / 10.0
}

#[cfg(test)]
#[path = "audio_book_state_tests.rs"]
mod tests;
