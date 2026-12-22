use std::collections::HashSet;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slimllm_audio::book::LineStatus;
use slimllm_audio::session::Session;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookRow {
    pub line_id: String,
    pub text: String,
    pub narrator: Option<String>,
    pub status: LineStatus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BookClick {
    pub ctrl: bool,
    pub shift: bool,
}

#[derive(Debug)]
pub enum BookAction {
    OpenDialog,
    PasteClipboard,
    ImportPath(PathBuf),
    PasteText(String),
    Regen(String),
}

pub enum BookReply {
    ImportFinished(Result<Session, String>),
    ImportCancelled,
}

impl fmt::Debug for BookReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ImportFinished(Ok(session)) => write!(
                formatter,
                "ImportFinished({:?}, {} lines)",
                session.book().name,
                session.book().lines.len()
            ),
            Self::ImportFinished(Err(error)) => formatter
                .debug_tuple("ImportFinished")
                .field(error)
                .finish(),
            Self::ImportCancelled => formatter.write_str("ImportCancelled"),
        }
    }
}

/// Book data for the Audio central view. Session remains the model source of truth.
pub struct AudioBookState {
    pub session: Option<Arc<Mutex<Session>>>,
    pub rows: Vec<BookRow>,
    pub book_name_text: String,
    pub book_name_saved: String,
    pub pause_line_seconds: f32,
    pub pause_sentence_seconds: f32,
    pub selection: HashSet<String>,
    pub anchor: Option<String>,
    pub hovered_row: Option<String>,
    pub clear_lines_confirmation: bool,
    pub importing: bool,
    pub message: Option<String>,
    /// Changes only when row data changes, not when selection or hover moves.
    pub row_version: u64,
    pub scroll_offset_y: f32,
    pub last_visible_rows: usize,
    pub last_visible_range: Range<usize>,
}

impl Default for AudioBookState {
    fn default() -> Self {
        Self {
            session: None,
            rows: Vec::new(),
            book_name_text: String::new(),
            book_name_saved: String::new(),
            pause_line_seconds: 0.0,
            pause_sentence_seconds: 0.0,
            selection: HashSet::new(),
            anchor: None,
            hovered_row: None,
            clear_lines_confirmation: false,
            importing: false,
            message: None,
            row_version: 0,
            scroll_offset_y: 0.0,
            last_visible_rows: 0,
            last_visible_range: 0..0,
        }
    }
}

impl fmt::Debug for AudioBookState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AudioBookState")
            .field("book_name", &self.book_name())
            .field("line_count", &self.rows.len())
            .field("row_version", &self.row_version)
            .finish()
    }
}

#[path = "audio_book_state.rs"]
mod state_ops;

#[cfg(test)]
#[path = "audio_book_tests.rs"]
mod tests;
