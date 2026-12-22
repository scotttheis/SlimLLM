//! Saved chats: one versioned JSON file per chat in the chats dir. The file is also the
//! export format (the project plan Section 2), so the shape is plain and documented here:
//!
//! ```json
//! {"format_version": 1, "id": "20261109-211500-a1b2c3", "title": "Rust help",
//!  "model": "chimera", "system_prompt": null,
//!  "created": "2026-11-09T21:15:00Z", "updated": "2026-11-09T21:16:02Z",
//!  "messages": [
//!    {"role": "user", "content": "hi", "time": "2026-11-09T21:15:00Z"},
//!    {"role": "assistant", "content": "", "time": "...",
//!     "tool_calls": [{"id": "c1", "type": "function",
//!                     "function": {"name": "srv__echo", "arguments": "{}"}}]},
//!    {"role": "tool", "content": "result", "time": "...", "tool_call_id": "c1"}]}
//! ```

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::chat::{ToolCall, WireMessage};
use crate::{Error, Result};

/// Title of a chat until the user or the first question names it.
pub const NEW_CHAT_TITLE: &str = "New chat";

/// Version of the chat file format written by this build.
pub const CHAT_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub format_version: u32,
    pub id: String,
    pub title: String,
    pub model: Option<String>,
    pub system_prompt: Option<String>,
    /// RFC 3339 UTC times.
    pub created: String,
    pub updated: String,
    pub messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// `system`, `user`, `assistant` or `tool`.
    pub role: String,
    #[serde(default)]
    pub content: String,
    pub time: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_owned(),
            content: content.into(),
            time: now(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// The message as the API expects it (without the time).
    #[must_use]
    pub fn to_wire(&self) -> WireMessage {
        WireMessage {
            role: self.role.clone(),
            content: self.content.clone(),
            tool_calls: self.tool_calls.clone(),
            tool_call_id: self.tool_call_id.clone(),
        }
    }
}

impl Chat {
    /// A new, empty chat with a fresh id. The title is "New chat" until set.
    #[must_use]
    pub fn new() -> Self {
        let created = now();
        Self {
            format_version: CHAT_FORMAT_VERSION,
            id: new_id(),
            title: NEW_CHAT_TITLE.into(),
            model: None,
            system_prompt: None,
            updated: created.clone(),
            created,
            messages: Vec::new(),
        }
    }
}

impl Default for Chat {
    fn default() -> Self {
        Self::new()
    }
}

/// What the chat list shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub model: Option<String>,
    pub updated: String,
    pub message_count: usize,
}

/// Saved chats, newest first, plus a readable note for each file that could not be read
/// (a broken file never hides the others).
#[derive(Debug, Default)]
pub struct ChatList {
    pub chats: Vec<ChatSummary>,
    pub problems: Vec<String>,
}

/// Where chats are kept. A small trait so another storage can be added without touching
/// the front ends (the project plan Section 2).
pub trait ChatStore {
    fn list(&self) -> Result<ChatList>;
    fn load(&self, id: &str) -> Result<Chat>;
    /// Saves the chat; `updated` is set to now.
    fn save(&self, chat: &mut Chat) -> Result<()>;
    fn delete(&self, id: &str) -> Result<()>;
    /// Saves a chat brought in from elsewhere and keeps its own dates (`updated` is only
    /// set to now when it has none that can be read). Stores that cannot do this just save.
    fn import(&self, chat: &mut Chat) -> Result<()> {
        self.save(chat)
    }
}

/// One `<id>.json` file per chat in a folder.
pub struct JsonChatStore {
    dir: PathBuf,
    /// What `list` last read from each file. The desktop app lists after every save, and
    /// parsing the whole history each time cost it a frame.
    seen: Mutex<HashMap<PathBuf, (FileStamp, ChatSummary)>>,
}

/// Changes when a file is rewritten, by this program or another.
type FileStamp = (SystemTime, u64);

fn file_stamp(entry: &fs::DirEntry) -> Option<FileStamp> {
    let meta = fs::metadata(entry.path()).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl JsonChatStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            seen: Mutex::default(),
        }
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        let valid = !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !valid {
            return Err(Error::Message(format!("invalid chat id '{id}'")));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }
}

impl ChatStore for JsonChatStore {
    fn list(&self) -> Result<ChatList> {
        let mut list = ChatList::default();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(list),
            Err(error) => return Err(io_error("read chats folder", &self.dir, &error)),
        };
        let mut cache = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut seen = HashMap::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let stamp = file_stamp(&entry);
            if let Some((old, summary)) = cache.remove(&path)
                && Some(old) == stamp
            {
                list.chats.push(summary.clone());
                seen.insert(path, (old, summary));
                continue;
            }
            match read_chat(&path) {
                Ok(chat) => {
                    let summary = ChatSummary {
                        message_count: chat.messages.len(),
                        id: chat.id,
                        title: chat.title,
                        model: chat.model,
                        updated: chat.updated,
                    };
                    list.chats.push(summary.clone());
                    if let Some(stamp) = stamp {
                        seen.insert(path, (stamp, summary));
                    }
                }
                Err(error) => list.problems.push(error.to_string()),
            }
        }
        *cache = seen;
        // RFC 3339 UTC strings sort by time.
        list.chats
            .sort_by(|a, b| b.updated.cmp(&a.updated).then(a.id.cmp(&b.id)));
        Ok(list)
    }

    fn load(&self, id: &str) -> Result<Chat> {
        read_chat(&self.path(id)?)
    }

    fn save(&self, chat: &mut Chat) -> Result<()> {
        let path = self.path(&chat.id)?;
        fs::create_dir_all(&self.dir)
            .map_err(|error| io_error("create chats folder", &self.dir, &error))?;
        chat.updated = now();
        let text = serde_json::to_string_pretty(chat)
            .map_err(|error| Error::Message(format!("cannot encode chat: {error}")))?;
        write_atomic(&path, &text)
    }

    fn import(&self, chat: &mut Chat) -> Result<()> {
        let path = self.path(&chat.id)?;
        fs::create_dir_all(&self.dir)
            .map_err(|error| io_error("create chats folder", &self.dir, &error))?;
        if days_ago(&chat.updated).is_none() {
            chat.updated = now();
        }
        if days_ago(&chat.created).is_none() {
            chat.created.clone_from(&chat.updated);
        }
        let text = serde_json::to_string_pretty(chat)
            .map_err(|error| Error::Message(format!("cannot encode chat: {error}")))?;
        write_atomic(&path, &text)
    }

    fn delete(&self, id: &str) -> Result<()> {
        let path = self.path(id)?;
        fs::remove_file(&path).map_err(|error| io_error("delete chat", &path, &error))
    }
}

/// Reads one chat file (a saved chat or an exported one) from any folder.
pub fn read_chat(path: &Path) -> Result<Chat> {
    let text = fs::read_to_string(path).map_err(|error| io_error("read chat", path, &error))?;
    let chat: Chat = serde_json::from_str(&text).map_err(|error| {
        Error::Message(format!("cannot read chat '{}': {error}", path.display()))
    })?;
    if chat.format_version > CHAT_FORMAT_VERSION {
        return Err(Error::Message(format!(
            "chat '{}' has format_version {}; this SlimLLM reads up to {CHAT_FORMAT_VERSION}",
            path.display(),
            chat.format_version
        )));
    }
    Ok(chat)
}

/// Temp file in the same folder, then rename: a crash never leaves a half-written chat.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|error| io_error("write", &tmp, &error))?;
    fs::rename(&tmp, path).map_err(|error| {
        let _ = fs::remove_file(&tmp);
        io_error("write", path, &error)
    })
}

fn io_error(what: &str, path: &Path, error: &std::io::Error) -> Error {
    Error::Message(format!("cannot {what} '{}': {error}", path.display()))
}

/// Current UTC time as RFC 3339 (`2026-11-09T21:15:00Z`), whole seconds.
#[must_use]
pub fn now() -> String {
    let now = OffsetDateTime::now_utc();
    now.replace_nanosecond(0)
        .unwrap_or(now)
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// A file's last-changed time as a chat date stamp, for imports that carry no date.
#[must_use]
pub fn stamp_of(time: std::time::SystemTime) -> String {
    let t = OffsetDateTime::from(time);
    t.replace_nanosecond(0)
        .unwrap_or(t)
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// How many calendar days ago, in this PC's time zone, an `updated` stamp was: 0 today,
/// 1 yesterday. `None` when the text is not a `YYYY-MM-DDTHH:MM:SSZ` stamp.
#[must_use]
pub fn days_ago(updated: &str) -> Option<i64> {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    days_between(updated, OffsetDateTime::now_utc().to_offset(offset))
}

/// [`days_ago`] against a given "now" (its offset is the time zone used).
#[must_use]
pub fn days_between(updated: &str, now: OffsetDateTime) -> Option<i64> {
    let b = updated.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' {
        return None;
    }
    let num = |range: std::ops::Range<usize>| updated.get(range)?.parse::<u32>().ok();
    let month = time::Month::try_from(u8::try_from(num(5..7)?).ok()?).ok()?;
    let date = time::Date::from_calendar_date(
        i32::try_from(num(0..4)?).ok()?,
        month,
        u8::try_from(num(8..10)?).ok()?,
    )
    .ok()?;
    let clock = time::Time::from_hms(
        u8::try_from(num(11..13)?).ok()?,
        u8::try_from(num(14..16)?).ok()?,
        u8::try_from(num(17..19)?).ok()?,
    )
    .ok()?;
    let local = date.with_time(clock).assume_utc().to_offset(now.offset());
    Some((now.date() - local.date()).whole_days())
}

/// "NOV 24" (with the year when it is not this year) for a day `days_ago` calendar days
/// back, in this PC's time zone.
#[must_use]
pub fn day_label(days_ago: i64) -> String {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let now = OffsetDateTime::now_utc().to_offset(offset);
    day_label_from(days_ago, now)
}

/// [`day_label`] against a given "now".
#[must_use]
pub fn day_label_from(days_ago: i64, now: OffsetDateTime) -> String {
    let Some(date) = now.date().checked_sub(time::Duration::days(days_ago)) else {
        return "EARLIER".into();
    };
    let month = format!("{:?}", date.month()).to_uppercase();
    let month = &month[..3];
    if date.year() == now.year() {
        format!("{month} {}", date.day())
    } else {
        format!("{month} {}, {}", date.day(), date.year())
    }
}

/// `YYYYMMDD-HHMMSS-<6 hex>`: sortable, readable, and unique enough for one user.
fn new_id() -> String {
    let now = OffsetDateTime::now_utc();
    let random: [u8; 3] = rand::random();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        hex::encode(random)
    )
}

#[cfg(test)]
#[path = "chats_tests.rs"]
mod tests;
