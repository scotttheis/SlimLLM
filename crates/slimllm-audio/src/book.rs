//! Book data types, format validation and saved-book listing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use crate::{AudioError, Result};

pub use crate::split::SplitMode;

pub const BOOK_FORMAT_VERSION: u32 = 1;
pub(crate) const BOOK_TRANSACTION_PREFIX: &str = ".slimllm-book-transaction-";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    pub format_version: u32,
    pub name: String,
    pub source_sha256: String,
    pub settings: BookSettings,
    pub lines: Vec<BookLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookSettings {
    pub pause_line_ms: u32,
    pub pause_sentence_ms: u32,
    pub split: SplitMode,
}

impl Default for BookSettings {
    fn default() -> Self {
        Self {
            pause_line_ms: 0,
            pause_sentence_ms: 0,
            split: SplitMode::Sentence,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookLine {
    pub id: String,
    pub text: String,
    #[serde(deserialize_with = "required_option")]
    pub narrator: Option<String>,
    pub status: LineStatus,
    #[serde(deserialize_with = "required_option")]
    pub audio: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub audio_narrator: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub audio_engine: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub duration: Option<f64>,
    #[serde(deserialize_with = "required_option")]
    pub failure: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineStatus {
    None,
    Done,
    Stale,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedBook {
    pub name: String,
    pub path: PathBuf,
}

impl Book {
    /// Build a new book and calculate the hash of its imported source text.
    pub fn new(
        name: impl Into<String>,
        source: &str,
        settings: BookSettings,
        lines: Vec<BookLine>,
    ) -> Result<Self> {
        let book = Self {
            format_version: BOOK_FORMAT_VERSION,
            name: name.into(),
            source_sha256: source_sha256(source),
            settings,
            lines,
        };
        validate_document(&book, source, Path::new(&book.name))?;
        Ok(book)
    }
}

impl BookLine {
    pub fn new(id: impl Into<String>, text: impl Into<String>, narrator: Option<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            narrator,
            status: LineStatus::None,
            audio: None,
            audio_narrator: None,
            audio_engine: None,
            duration: None,
            failure: None,
        }
    }
}

/// SHA-256 of the UTF-8 text stored in `source.txt`, encoded as lowercase hex.
#[must_use]
pub fn source_sha256(source: &str) -> String {
    hex::encode(Sha256::digest(source.as_bytes()))
}

/// Reject names that can escape the books folder or are invalid on Windows.
#[must_use]
pub fn valid_book_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.contains("..")
        && !name.starts_with(BOOK_TRANSACTION_PREFIX)
        && !name.ends_with(['.', ' '])
        && !is_windows_reserved_device(name)
        && !name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'
                )
        })
}

/// Read and validate the complete saved book before returning its manifest.
pub fn load_book(folder: &Path) -> Result<Book> {
    crate::book_store::load_book_with_source(folder).map(|(book, _)| book)
}

/// List valid book directories in name order; a missing books directory is empty.
pub fn list_books(books_dir: &Path) -> Result<Vec<SavedBook>> {
    crate::book_store::list_books(books_dir)
}

pub(crate) fn validate_document(book: &Book, source: &str, path: &Path) -> Result<()> {
    if book.format_version != BOOK_FORMAT_VERSION {
        return Err(book_error(
            path,
            format!(
                "unsupported format_version {}; expected {}",
                book.format_version, BOOK_FORMAT_VERSION
            ),
        ));
    }
    if !valid_book_name(&book.name) {
        return Err(book_error(
            path,
            format!("invalid book name: {:?}", book.name),
        ));
    }
    if book.source_sha256 != source_sha256(source) {
        return Err(book_error(path, "source.txt does not match source_sha256"));
    }
    let mut ids = HashSet::new();
    for line in &book.lines {
        if !valid_line_id(&line.id) || !ids.insert(&line.id) {
            return Err(book_error(
                path,
                format!("invalid or duplicate line id: {:?}", line.id),
            ));
        }
        if let Some(audio) = &line.audio
            && audio != &format!("audio/{}.wav", line.id)
        {
            return Err(book_error(
                path,
                format!("line {:?} has an invalid audio path", line.id),
            ));
        }
        if line.status == LineStatus::Done && line.audio.is_none() {
            return Err(book_error(
                path,
                format!("done line {:?} has no audio file", line.id),
            ));
        }
        if line
            .duration
            .is_some_and(|duration| !duration.is_finite() || duration < 0.0)
        {
            return Err(book_error(
                path,
                format!("line {:?} has an invalid duration", line.id),
            ));
        }
    }
    Ok(())
}

fn valid_line_id(id: &str) -> bool {
    !id.is_empty()
        && !is_windows_reserved_device(id)
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn is_windows_reserved_device(name: &str) -> bool {
    let basename = name.split('.').next().map_or(name, |part| part);
    let basename = basename.trim_end_matches([' ', '.']).to_ascii_uppercase();
    matches!(
        basename.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn required_option<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

pub(crate) fn book_error(path: &Path, error: impl std::fmt::Display) -> AudioError {
    AudioError::Import {
        path: path.to_path_buf(),
        reason: error.to_string(),
    }
}
