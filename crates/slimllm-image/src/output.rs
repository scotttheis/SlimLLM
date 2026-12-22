//! The Output folder (PHASE21_DESIGN.md 21A): every finished picture is copied there, and a
//! turn counts as copied only while that file still has the picture's bytes. Blocking; callers
//! use `spawn_blocking`. Nothing here overwrites a file of the person's.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{ImageError, Result};
use crate::ops_types::Copied;
use crate::store::{Store, tmp_name};
use crate::store_types::{Turn, TurnStatus};

const FILE: &str = "output.json";
const OUTPUT_VERSION: u32 = 1;
const TITLE_CHARS: usize = 40;
const MAX_NAMES: u32 = 10_000;

/// One copy at a time in this program: two would give the same picture two names.
static COPY_LOCK: Mutex<()> = Mutex::new(());

/// The Output folder setting; `None` until the person picks one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub folder: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct OutputFile {
    format_version: u32,
    folder: PathBuf,
}

fn store_err(text: impl Into<String>) -> ImageError {
    ImageError::Store(text.into())
}

fn hash_of(path: &Path) -> std::io::Result<String> {
    Ok(hex::encode(Sha256::digest(fs::read(path)?)))
}

/// `2026-12-12_14-03-22_<title>`, safe on every file system.
fn file_stem(created: &str, title: &str) -> String {
    let when: String = created
        .chars()
        .take(19)
        .map(|c| match c {
            'T' => '_',
            ':' => '-',
            other => other,
        })
        .filter(|c| c.is_ascii_digit() || *c == '-' || *c == '_')
        .collect();
    let kept: String = title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .collect();
    let short: String = kept.trim().chars().take(TITLE_CHARS).collect();
    let short = short.trim();
    let name = if short.is_empty() { "picture" } else { short };
    format!("{when}_{name}")
}

/// Creates an empty file under the first free name, so no other program can take it.
fn claim_name(folder: &Path, stem: &str) -> Result<PathBuf> {
    for n in 1..=MAX_NAMES {
        let name = if n == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}_{n}.png")
        };
        let path = folder.join(name);
        match fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(_) if path.exists() => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(store_err(
        "There is no free file name in the Output folder.",
    ))
}

/// Temp file, rename onto a claimed name, then read back and compare.
fn place(folder: &Path, stem: &str, bytes: &[u8], sha256: &str) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let tmp = folder.join(format!(".{}.tmp", hex::encode(rand::random::<[u8; 6]>())));
    let mut file = fs::File::create_new(&tmp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let placed = written.map_err(ImageError::from).and_then(|()| {
        let target = claim_name(folder, stem)?;
        let good = fs::rename(&tmp, &target)
            .and_then(|()| hash_of(&target))
            .map_err(ImageError::from)
            .and_then(|hash| {
                if hash == sha256 {
                    Ok(())
                } else {
                    Err(store_err("The copy does not match the picture."))
                }
            });
        match good {
            Ok(()) => Ok(target),
            Err(error) => {
                // Ours: the name was free a moment ago.
                let _ = fs::remove_file(&target);
                Err(error)
            }
        }
    });
    if placed.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    placed
}

impl Store {
    /// Read from disk on every call: the window, MCP and CLI share the setting.
    #[must_use]
    pub fn output(&self) -> Output {
        let path = self.images_dir().join(FILE);
        let Ok(text) = fs::read_to_string(&path) else {
            return Output::default();
        };
        match serde_json::from_str::<OutputFile>(&text) {
            Ok(f) if f.format_version <= OUTPUT_VERSION && f.folder.is_absolute() => Output {
                folder: Some(f.folder),
            },
            _ => {
                tracing::warn!("ignoring {}: not a usable setting", path.display());
                Output::default()
            }
        }
    }

    /// Creates the folder and remembers it. Copies nothing; see [`Store::copy_missing`].
    pub fn set_output(&self, folder: &Path) -> Result<()> {
        if !folder.is_absolute() {
            return Err(store_err("Give the full path of the Output folder."));
        }
        fs::create_dir_all(folder)?;
        let own = self.images_dir().canonicalize().ok();
        if own.is_some_and(|own| folder.canonicalize().is_ok_and(|f| f.starts_with(own))) {
            return Err(store_err(
                "Choose a folder outside SlimLLM's own picture storage.",
            ));
        }
        let setting = OutputFile {
            format_version: OUTPUT_VERSION,
            folder: folder.to_path_buf(),
        };
        let text = serde_json::to_string_pretty(&setting)
            .map_err(|e| store_err(format!("cannot encode the Output folder: {e}")))?;
        fs::create_dir_all(self.images_dir())?;
        let path = self.images_dir().join(FILE);
        let tmp = tmp_name(&path);
        fs::write(&tmp, text)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// The recorded copy exists, is outside our own storage and has the picture's bytes.
    #[must_use]
    pub fn confirmed(&self, turn: &Turn) -> bool {
        let (Some(result), Some(copy)) = (&turn.result, &turn.copy) else {
            return false;
        };
        let copy = Path::new(copy);
        !self.owns(copy) && hash_of(copy).is_ok_and(|hash| hash == result.sha256)
    }

    /// Copies a finished picture to the Output folder and records where. A confirmed copy is
    /// left as it is, even when it is in an earlier Output folder.
    pub fn copy_out(&self, id: &str, turn_id: &str) -> Result<PathBuf> {
        let _guard = COPY_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = self.output().folder.ok_or(ImageError::NoOutput)?;
        let conversation = self.open(id, &|_| true, true)?;
        let turn = conversation
            .turns
            .iter()
            .find(|t| t.id == turn_id)
            .ok_or_else(|| store_err(format!("no turn '{turn_id}'")))?;
        let result = turn
            .result
            .as_ref()
            .ok_or_else(|| store_err("There is no finished picture to copy."))?;
        if let (true, Some(copy)) = (self.confirmed(turn), &turn.copy) {
            return Ok(PathBuf::from(copy));
        }
        let bytes = fs::read(self.picture_path(id, &result.file)?)?;
        let stem = file_stem(&turn.created, &conversation.title);
        let target = place(&folder, &stem, &bytes, &result.sha256)?;
        let recorded = target
            .to_str()
            .ok_or_else(|| store_err("The Output folder's name cannot be saved."))?
            .to_string();
        self.record(id, |c| {
            let turn = c
                .turns
                .iter_mut()
                .find(|t| t.id == turn_id)
                .ok_or_else(|| store_err(format!("no turn '{turn_id}'")))?;
            turn.copy = Some(recorded.clone());
            Ok(())
        })?;
        Ok(target)
    }

    /// Copies every finished picture that has no confirmed copy.
    pub fn copy_missing(&self) -> Copied {
        self.copy_where(|turn| !self.confirmed(turn))
    }

    /// Copies the pictures never copied (an earlier try failed). Cheap: nothing is hashed.
    pub(crate) fn copy_unrecorded(&self) -> Copied {
        self.copy_where(|turn| turn.copy.is_none())
    }

    fn copy_where(&self, wanted: impl Fn(&Turn) -> bool) -> Copied {
        let mut done = Copied::default();
        if self.output().folder.is_none() {
            done.first_error = Some(ImageError::NoOutput.to_string());
            return done;
        }
        for summary in self.list() {
            let Ok(conversation) = self.open(&summary.id, &|_| true, true) else {
                continue;
            };
            for turn in &conversation.turns {
                if turn.status != TurnStatus::Done || turn.result.is_none() || !wanted(turn) {
                    continue;
                }
                match self.copy_out(&summary.id, &turn.id) {
                    Ok(_) => done.copied += 1,
                    Err(error) => {
                        tracing::warn!(%error, id = summary.id, "could not copy a picture");
                        done.failed += 1;
                        done.first_error.get_or_insert_with(|| error.to_string());
                    }
                }
            }
        }
        done
    }
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
