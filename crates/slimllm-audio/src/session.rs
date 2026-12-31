//! Private working copies of imported or opened books.

use std::fs;
use std::path::{Path, PathBuf};

use slimllm_core::audio_config::AudioConfig;
use tempfile::{Builder, TempDir};

use crate::book::{Book, BookLine, BookSettings, LineStatus, valid_book_name};
use crate::book_store::{copy_book_folder, load_book_with_source, save_folder_atomic};
use crate::split::split_text;
use crate::words::{self, WordRule};
use crate::{AudioError, Result};

#[path = "session_edits.rs"]
mod edits;

/// An unsaved book backed by a private temporary working directory.
pub struct Session {
    working_folder: TempDir,
    book: Book,
    source: String,
}

impl Session {
    /// Start a fresh session from imported text; it never looks for a saved book.
    pub fn from_text(
        name: impl Into<String>,
        source: impl Into<String>,
        settings: BookSettings,
        narrator: Option<String>,
    ) -> Result<Self> {
        let name = name.into();
        if !valid_book_name(&name) {
            return Err(session_error(
                Path::new(&name),
                format!("invalid book name: {name:?}"),
            ));
        }
        let source = source.into();
        let lines = split_text(&source, settings.split)
            .into_iter()
            .enumerate()
            .map(|(index, text)| BookLine::new((index + 1).to_string(), text, narrator.clone()))
            .collect();
        let book = Book::new(name, &source, settings, lines)?;
        let working_folder = new_working_folder()?;
        write_new_book(working_folder.path(), &book, &source)?;
        Ok(Self {
            working_folder,
            book,
            source,
        })
    }

    /// Validate a saved book before allocating a temp folder, then copy it in full.
    pub fn open(folder: &Path) -> Result<Self> {
        load_book_with_source(folder)?;
        let working_folder = new_working_folder()?;
        copy_book_folder(folder, working_folder.path())?;
        let (book, source) = load_book_with_source(working_folder.path())?;
        Ok(Self {
            working_folder,
            book,
            source,
        })
    }

    /// Replace this session only after the requested saved book has opened cleanly.
    pub fn open_saved(&mut self, folder: &Path) -> Result<()> {
        let replacement = Self::open(folder)?;
        *self = replacement;
        Ok(())
    }

    #[must_use]
    pub fn book(&self) -> &Book {
        &self.book
    }

    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Path used by generation code to write `audio/<line id>.wav` in this session.
    pub fn audio_path(&self, line_id: &str) -> Result<PathBuf> {
        if !self.book.lines.iter().any(|line| line.id == line_id) {
            return Err(session_error(
                self.working_folder.path(),
                format!("unknown line id {line_id:?}"),
            ));
        }
        Ok(self
            .working_folder
            .path()
            .join("audio")
            .join(format!("{line_id}.wav")))
    }

    #[must_use]
    pub fn working_dir(&self) -> &Path {
        self.working_folder.path()
    }

    /// Record a completed generation after its WAV has been written to `audio_path`.
    pub fn record_line_done(
        &mut self,
        line_id: &str,
        audio_narrator: Option<String>,
        audio_engine: String,
        duration: f64,
    ) -> Result<()> {
        if !duration.is_finite() || duration < 0.0 {
            return Err(session_error(
                self.working_folder.path(),
                "line duration must be a finite non-negative number",
            ));
        }
        let audio_path = self.audio_path(line_id)?;
        let metadata =
            fs::symlink_metadata(&audio_path).map_err(|error| session_error(&audio_path, error))?;
        if !metadata.file_type().is_file() {
            return Err(session_error(
                &audio_path,
                "generated audio must be a regular file",
            ));
        }
        self.update_line(line_id, |line| {
            line.status = LineStatus::Done;
            line.audio = Some(format!("audio/{line_id}.wav"));
            line.audio_narrator = audio_narrator;
            line.audio_engine = Some(audio_engine);
            line.duration = Some(duration);
            line.failure = None;
        })
    }

    /// Record a failed generation, clearing audio metadata if its old WAV is missing.
    pub fn record_line_failure(&mut self, line_id: &str, failure: impl Into<String>) -> Result<()> {
        let audio_path = self.audio_path(line_id)?;
        let old_audio = self
            .book
            .lines
            .iter()
            .find(|line| line.id == line_id)
            .and_then(|line| line.audio.as_ref())
            .is_some();
        let audio_exists = if old_audio {
            match fs::symlink_metadata(&audio_path) {
                Ok(metadata) if metadata.file_type().is_file() => true,
                Ok(_) => return Err(session_error(&audio_path, "audio is not a regular file")),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(session_error(&audio_path, error)),
            }
        } else {
            false
        };
        let failure = failure.into();
        self.update_line(line_id, |line| {
            line.status = LineStatus::Failed;
            line.failure = Some(failure);
            if !audio_exists {
                line.audio = None;
                line.audio_narrator = None;
                line.audio_engine = None;
                line.duration = None;
            }
        })
    }

    /// Change saved book settings after validating their allowed ranges.
    pub fn set_settings(&mut self, settings: BookSettings) -> Result<()> {
        let mut updated = self.book.clone();
        updated.settings = settings;
        crate::book::validate_document(&updated, &self.source, self.working_folder.path())?;
        self.replace_book(updated)
    }

    /// Rename the book; invalid names leave the current session untouched.
    pub fn rename_book(&mut self, name: impl Into<String>) -> Result<()> {
        let mut updated = self.book.clone();
        updated.name = name.into();
        crate::book::validate_document(&updated, &self.source, self.working_folder.path())?;
        self.replace_book(updated)
    }

    /// Save to `[audio] books_dir/<name>` or the default books folder.
    pub fn save(&self, data_dir: &Path, config: &AudioConfig) -> Result<PathBuf> {
        let target = config.resolve_books_dir(data_dir).join(&self.book.name);
        self.save_to(&target)
    }

    /// Save to the selected book folder as a staged, atomic folder replacement.
    pub fn save_to(&self, folder: &Path) -> Result<PathBuf> {
        if !valid_book_name(&self.book.name) {
            return Err(session_error(
                folder,
                format!("invalid book name: {:?}", self.book.name),
            ));
        }
        save_folder_atomic(&self.book, &self.source, self.working_folder.path(), folder)?;
        Ok(folder.to_path_buf())
    }

    fn find_line_mut(&mut self, line_id: &str) -> Result<&mut BookLine> {
        self.book
            .lines
            .iter_mut()
            .find(|line| line.id == line_id)
            .ok_or_else(|| {
                session_error(
                    self.working_folder.path(),
                    format!("unknown line id {line_id:?}"),
                )
            })
    }

    fn update_line(&mut self, line_id: &str, update: impl FnOnce(&mut BookLine)) -> Result<()> {
        let index = self
            .book
            .lines
            .iter()
            .position(|line| line.id == line_id)
            .ok_or_else(|| {
                session_error(
                    self.working_folder.path(),
                    format!("unknown line id {line_id:?}"),
                )
            })?;
        let previous = self.book.lines[index].clone();
        update(&mut self.book.lines[index]);
        if let Err(error) = self.persist_manifest() {
            self.book.lines[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    fn replace_book(&mut self, updated: Book) -> Result<()> {
        let previous = std::mem::replace(&mut self.book, updated);
        if let Err(error) = self.persist_manifest() {
            self.book = previous;
            return Err(error);
        }
        Ok(())
    }

    fn persist_manifest(&self) -> Result<()> {
        let path = self.working_folder.path().join("book.json");
        let bytes =
            serde_json::to_vec_pretty(&self.book).map_err(|error| session_error(&path, error))?;
        fs::write(&path, bytes).map_err(|error| session_error(&path, error))
    }
}

const WORKING_PREFIX: &str = "slimllm-audio-session-";

/// Removes the working folders, and the sound in them, of programs that ended without
/// cleaning up. Those of a running program stay.
pub fn sweep_left_over() {
    sweep(
        &std::env::temp_dir(),
        &slimllm_core::engine::process::is_alive,
    );
}

pub(crate) fn sweep(temp: &Path, alive: &dyn Fn(u32) -> bool) {
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(WORKING_PREFIX) else {
            continue;
        };
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let owner = rest
            .split_once('-')
            .and_then(|(pid, _)| pid.parse::<u32>().ok());
        let _ = match owner {
            Some(pid) if alive(pid) => Ok(()),
            Some(_) => std::fs::remove_dir_all(entry.path()),
            // From an older version, whose owner is not known: only when it is empty.
            None => std::fs::remove_dir(entry.path()),
        };
    }
}

fn new_working_folder() -> Result<TempDir> {
    Builder::new()
        .prefix(&format!("{WORKING_PREFIX}{}-", std::process::id()))
        .tempdir()
        .map_err(|error| session_error(&std::env::temp_dir(), error))
}

fn write_new_book(folder: &Path, book: &Book, source: &str) -> Result<()> {
    let audio_dir = folder.join("audio");
    fs::create_dir(&audio_dir).map_err(|error| session_error(&audio_dir, error))?;
    let source_path = folder.join("source.txt");
    fs::write(&source_path, source).map_err(|error| session_error(&source_path, error))?;
    let manifest_path = folder.join("book.json");
    let bytes =
        serde_json::to_vec_pretty(book).map_err(|error| session_error(&manifest_path, error))?;
    fs::write(&manifest_path, bytes).map_err(|error| session_error(&manifest_path, error))
}

fn mark_stale(line: &mut BookLine) {
    if line.status == LineStatus::Done {
        line.status = LineStatus::Stale;
    }
}

fn session_error(path: &Path, error: impl std::fmt::Display) -> AudioError {
    AudioError::Import {
        path: path.to_path_buf(),
        reason: error.to_string(),
    }
}
