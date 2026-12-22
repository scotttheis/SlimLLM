//! The conversation folder on disk (the image design notes `## Store`). Blocking; callers use
//! `spawn_blocking`. Nothing here deletes anything
//! or overwrites a picture (Retry's delete is in `replace.rs`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::error::{ImageError, Result};
use crate::store_types::{
    Conversation, FORMAT_VERSION, MadeWith, Turn, TurnResult, TurnStatus, check_version,
    new_conversation_id, title_from,
};

const CLOSED_TEXT: &str = "SlimLLM was closed while this picture was being made.";
const MAX_TRIES: usize = 5;

/// One lock for the whole program: two `Store` values on one folder must not interleave.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub updated: String,
    pub pictures: usize,
    pub newest_picture: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Store {
    images_dir: PathBuf,
}

fn store_err(text: impl Into<String>) -> ImageError {
    ImageError::Store(text.into())
}

fn check_id(id: &str) -> Result<()> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(store_err(format!("invalid conversation id '{id}'")))
    }
}

/// Turn ids and file names that go into a path.
fn check_part(part: &str) -> Result<()> {
    check_id(part)
}

pub(crate) fn tmp_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

fn write_tmp(path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let tmp = tmp_name(path);
    let mut file = fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(tmp)
}

fn read_conversation(path: &Path) -> Result<Conversation> {
    let text = fs::read_to_string(path)?;
    let conversation: Conversation = serde_json::from_str(&text)
        .map_err(|e| store_err(format!("{} is damaged: {e}", path.display())))?;
    check_version(&conversation)?;
    Ok(conversation)
}

impl Store {
    #[must_use]
    pub fn new(images_dir: PathBuf) -> Self {
        Self { images_dir }
    }

    pub(crate) fn images_dir(&self) -> &Path {
        &self.images_dir
    }

    #[must_use]
    pub fn conversations_dir(&self) -> PathBuf {
        self.images_dir.join("conversations")
    }

    /// True for a path inside the Images data folder, whose files are never overwritten.
    pub(crate) fn owns(&self, path: &Path) -> bool {
        let parent = path.parent().and_then(|p| p.canonicalize().ok());
        let own = self.images_dir.canonicalize().ok();
        matches!((parent, own), (Some(parent), Some(own)) if parent.starts_with(&own))
    }

    pub(crate) fn folder(&self, id: &str) -> Result<PathBuf> {
        check_id(id)?;
        Ok(self.conversations_dir().join(id))
    }

    fn json_path(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder(id)?.join("conversation.json"))
    }

    /// Absolute path of a file named inside a conversation (`pictures/t0001.png`).
    pub fn picture_path(&self, id: &str, file: &str) -> Result<PathBuf> {
        let mut path = self.folder(id)?;
        for part in file.split('/') {
            if part == ".." || part.is_empty() || part.contains('\\') || part.contains(':') {
                return Err(store_err(format!("invalid file name '{file}'")));
            }
            path.push(part);
        }
        Ok(path)
    }

    fn write_json(&self, conversation: &Conversation) -> Result<()> {
        let path = self.json_path(&conversation.id)?;
        let text = serde_json::to_string_pretty(conversation)
            .map_err(|e| store_err(format!("cannot encode conversation: {e}")))?;
        let tmp = write_tmp(&path, text.as_bytes())?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// A new conversation whose title comes from the first prompt.
    pub fn create(&self, prompt: &str) -> Result<Conversation> {
        let _guard = WRITE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = slimllm_core::chats::now();
        let conversation = Conversation {
            format_version: FORMAT_VERSION,
            revision: 1,
            id: new_conversation_id(),
            title: title_from(prompt),
            created: now.clone(),
            updated: now,
            turns: Vec::new(),
            removed_up_to: 0,
        };
        let folder = self.folder(&conversation.id)?;
        fs::create_dir_all(folder.join("pictures"))?;
        fs::create_dir_all(folder.join("attached"))?;
        self.write_json(&conversation)?;
        Ok(conversation)
    }

    /// Read from disk, change with `f`, write with `revision + 1`. When another program wrote
    /// in between, it starts over with the fresh file (`f` runs again), at most 5 times.
    pub fn update<R>(&self, id: &str, f: impl FnMut(&mut Conversation) -> Result<R>) -> Result<R> {
        self.change(id, true, f)
    }

    /// [`Store::update`] for bookkeeping: the conversation keeps its place in the list.
    pub(crate) fn record<R>(
        &self,
        id: &str,
        f: impl FnMut(&mut Conversation) -> Result<R>,
    ) -> Result<R> {
        self.change(id, false, f)
    }

    fn change<R>(
        &self,
        id: &str,
        touch: bool,
        mut f: impl FnMut(&mut Conversation) -> Result<R>,
    ) -> Result<R> {
        let path = self.json_path(id)?;
        let _guard = WRITE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for _ in 0..MAX_TRIES {
            let mut conversation = read_conversation(&path)?;
            let read_revision = conversation.revision;
            let result = f(&mut conversation)?;
            if read_conversation(&path)?.revision != read_revision {
                continue;
            }
            conversation.revision = read_revision + 1;
            if touch {
                conversation.updated = slimllm_core::chats::now();
            }
            self.write_json(&conversation)?;
            return Ok(result);
        }
        Err(store_err(
            "This conversation was changed by another SlimLLM window. Try again.",
        ))
    }

    /// A `running` turn shows as failed unless this program is making it or an Images
    /// lease is alive. The file is not changed.
    pub fn open(
        &self,
        id: &str,
        making_here: &dyn Fn(&str) -> bool,
        images_lease_alive: bool,
    ) -> Result<Conversation> {
        let mut conversation = read_conversation(&self.json_path(id)?)?;
        if !images_lease_alive {
            for turn in &mut conversation.turns {
                if turn.status == TurnStatus::Running && !making_here(&turn.id) {
                    turn.status = TurnStatus::Failed;
                    turn.error = Some(CLOSED_TEXT.to_string());
                }
            }
        }
        Ok(conversation)
    }

    /// Newest first. Damaged conversations are skipped (and left alone).
    #[must_use]
    pub fn list(&self) -> Vec<Summary> {
        let Ok(entries) = fs::read_dir(self.conversations_dir()) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path().join("conversation.json");
            if !path.is_file() {
                continue;
            }
            match read_conversation(&path) {
                Ok(c) => {
                    let pictures = c
                        .turns
                        .iter()
                        .filter(|t| t.status == TurnStatus::Done && t.result.is_some())
                        .count();
                    let newest_picture = c
                        .latest_result()
                        .and_then(|t| t.result.as_ref())
                        .and_then(|r| self.picture_path(&c.id, &r.file).ok());
                    found.push(Summary {
                        id: c.id,
                        title: c.title,
                        updated: c.updated,
                        pictures,
                        newest_picture,
                    });
                }
                Err(error) => tracing::warn!("skipping {}: {error}", path.display()),
            }
        }
        found.sort_by(|a, b| b.updated.cmp(&a.updated).then(b.id.cmp(&a.id)));
        found
    }

    /// Writes `pictures/<turn>.png`; never replaces a file. Returns (file, sha256).
    pub fn save_picture(&self, id: &str, turn: &str, png: &[u8]) -> Result<(String, String)> {
        check_part(turn)?;
        let file = format!("pictures/{turn}.png");
        let target = self.picture_path(id, &file)?;
        if target.exists() {
            return Err(store_err("picture already exists"));
        }
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = write_tmp(&target, png)?;
        if target.exists() {
            return Err(store_err("picture already exists"));
        }
        fs::rename(&tmp, &target)?;
        Ok((file, hex::encode(Sha256::digest(png))))
    }

    /// Byte-for-byte copy to `attached/<turn>-<n>.<ext>`; never replaces a file.
    /// Returns (file, original name).
    pub fn save_attachment(
        &self,
        id: &str,
        turn: &str,
        n: u32,
        source: &Path,
    ) -> Result<(String, String)> {
        check_part(turn)?;
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("picture")
            .to_string();
        let ext = source
            .extension()
            .and_then(|s| s.to_str())
            .filter(|e| {
                !e.is_empty() && e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let file = format!("attached/{turn}-{n}.{ext}");
        let target = self.picture_path(id, &file)?;
        if target.exists() {
            return Err(store_err("picture already exists"));
        }
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = tmp_name(&target);
        fs::copy(source, &tmp)?;
        if target.exists() {
            return Err(store_err("picture already exists"));
        }
        fs::rename(&tmp, &target)?;
        Ok((file, name))
    }
}

impl Conversation {
    /// The turn to change. A finished picture is never changed.
    pub fn turn_mut(&mut self, id: &str) -> Result<&mut Turn> {
        let turn = self
            .turns
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| store_err(format!("no turn '{id}'")))?;
        if turn.status == TurnStatus::Done {
            return Err(store_err("that picture is already finished"));
        }
        Ok(turn)
    }

    /// The only way a turn leaves `running`: to done, failed or stopped.
    pub fn finish_turn(
        &mut self,
        id: &str,
        status: TurnStatus,
        error: Option<String>,
        result: Option<TurnResult>,
        made_with: Option<MadeWith>,
    ) -> Result<()> {
        if status == TurnStatus::Running {
            return Err(store_err("a turn cannot finish as running"));
        }
        let turn = self.turn_mut(id)?;
        if turn.status != TurnStatus::Running {
            return Err(store_err("that picture is not being made"));
        }
        turn.status = status;
        turn.error = error;
        turn.result = result;
        turn.made_with = made_with;
        Ok(())
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
