//! What the open desktop window is showing, and what MCP asks it to do (Rule 17). The window
//! and `slimllm mcp` are separate programs, so they meet in the data folder: the window
//! writes `window_state.json` whenever something on screen changes, and each request from MCP
//! is one small file in `window_requests/`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::engine::process::is_alive;

const STATE: &str = "window_state.json";
const REQUESTS: &str = "window_requests";
const SETTINGS: &str = "gui_settings.json";

#[path = "window_avatar.rs"]
mod avatar;
pub use avatar::{AvatarChange, AvatarNow, AvatarOrder, AvatarReply, LIGHTINGS, MotionOrder};

/// What an open window shows right now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    /// The window's process.
    pub pid: u32,
    /// `chat`, `audio`, `images` or `assistant`.
    pub tab: String,
    /// An answer is being written in Chat.
    pub answering: bool,
    /// The open chat is anonymous: it is never saved.
    pub anonymous: bool,
    /// Pictures waiting for their turn in Images.
    pub pictures_waiting: usize,
    /// The Voice section; `None` when this window has none.
    pub voice: Option<VoiceNow>,
    /// The pop-up from an outside app that is waiting for an answer.
    pub popup: Option<Popup>,
    /// The Assistant tab's character.
    pub avatar: AvatarNow,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceNow {
    /// The Voice switch is on.
    pub on: bool,
    /// The line under the switch ("Listening", ...).
    pub status: String,
    /// Reading aloud is paused.
    pub speech_paused: bool,
}

/// A request from an outside MCP app, shown as a dialog.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Popup {
    /// Give this back when answering, so a newer pop-up is never answered by mistake.
    pub id: u64,
    /// `use_model` (the app asks the local model to answer) or `question` (a form).
    pub kind: String,
    /// The outside app's name.
    pub app: String,
    /// The question of a form.
    pub message: String,
    /// `use_model`: the instructions the app wants the model to follow.
    pub instructions: Option<String>,
    /// `use_model`: the messages the app wants answered, as "role: text".
    pub messages: Vec<String>,
    /// `question`: what to fill in.
    pub fields: Vec<PopupField>,
    /// Why the last answer was not accepted.
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupField {
    pub name: String,
    pub title: Option<String>,
    /// `text`, `number`, `integer`, `boolean` or `choice`.
    pub kind: String,
    pub choices: Vec<String>,
    pub required: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupReply {
    /// Let the local model answer (`use_model`).
    Answer,
    /// Do not (`use_model`).
    Refuse,
    /// Send the filled form (`question`).
    Send,
    Decline,
    Cancel,
}

/// The read-aloud keys beside the Voice switch, and Preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speech {
    Preview,
    Play,
    Pause,
    Stop,
}

/// Choices in the Voice section; `None` leaves one as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceChange {
    pub on: Option<bool>,
    pub listen: Option<bool>,
    pub speak: Option<bool>,
    /// Empty text means the default voice.
    pub voice: Option<String>,
    /// Empty text means the system's device.
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub send_automatically: Option<bool>,
    pub pause_ms: Option<u32>,
    pub speech: Option<Speech>,
}

impl VoiceChange {
    /// The choices the settings file remembers, under its own names.
    fn saved(&self) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        let mut put = |key, value: Option<Value>| {
            if let Some(value) = value {
                out.push((key, value));
            }
        };
        put("listen", self.listen.map(Value::from));
        put("speak", self.speak.map(Value::from));
        put("voice", self.voice.clone().map(Value::from));
        put("input_device", self.input_device.clone().map(Value::from));
        put("output_device", self.output_device.clone().map(Value::from));
        put("auto_send", self.send_automatically.map(Value::from));
        put("silence_ms", self.pause_ms.map(Value::from));
        out
    }
}

/// Which Stop button to press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopWhat {
    Answer,
    Picture,
    Audiobook,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Request {
    Voice(VoiceChange),
    Popup {
        id: u64,
        reply: PopupReply,
        #[serde(default)]
        values: BTreeMap<String, String>,
    },
    Stop {
        what: StopWhat,
    },
    /// A new picture conversation, made when the ones before it are done.
    QueuePicture {
        prompt: String,
    },
    Avatar(AvatarChange),
    /// Save the character as it is seen now: see [`avatar_picture_file`].
    AvatarPicture {
        id: u64,
    },
    /// Answered in [`avatar_reply_file`].
    AvatarOrder {
        id: u64,
        order: AvatarOrder,
    },
}

/// Written by the window.
pub fn write_state(data_dir: &Path, state: &WindowState) -> std::io::Result<()> {
    let temporary = data_dir.join(format!("{STATE}.tmp"));
    std::fs::write(&temporary, serde_json::to_string(state)?)?;
    std::fs::rename(temporary, data_dir.join(STATE))
}

/// The window closed.
pub fn remove_state(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(STATE));
}

/// What the open window shows; `None` when no window is open.
pub fn read_state(data_dir: &Path) -> Option<WindowState> {
    let text = std::fs::read_to_string(data_dir.join(STATE)).ok()?;
    let state: WindowState = serde_json::from_str(&text).ok()?;
    is_alive(state.pid).then_some(state)
}

fn request_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(REQUESTS)
}

/// Where the window puts the picture asked for with `id`: a PNG, or the reason there is none
/// in the same place ending in `.txt`.
#[must_use]
pub fn avatar_picture_file(data_dir: &Path, id: u64) -> PathBuf {
    request_dir(data_dir).join(format!("avatar-{id}.png"))
}

/// Where the window answers the [`AvatarOrder`] with `id`, as an [`AvatarReply`].
#[must_use]
pub fn avatar_reply_file(data_dir: &Path, id: u64) -> PathBuf {
    request_dir(data_dir).join(format!("avatar-{id}.reply"))
}

/// Leaves a request for the open window. Check [`read_state`] first: with no window open a
/// request must not wait for the next one.
pub fn push_request(data_dir: &Path, request: &Request) -> std::io::Result<()> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let dir = request_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("{nanos:030}-{}-{count:010}", std::process::id());
    let temporary = dir.join(format!("{name}.tmp"));
    std::fs::write(&temporary, serde_json::to_string(request)?)?;
    std::fs::rename(temporary, dir.join(format!("{name}.json")))
}

fn request_files(data_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(request_dir(data_dir)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
}

/// Whether the window has something to pick up.
pub fn has_requests(data_dir: &Path) -> bool {
    !request_files(data_dir).is_empty()
}

/// The requests since the last call, oldest first; each is reported once.
pub fn take_requests(data_dir: &Path) -> Vec<Request> {
    request_files(data_dir)
        .into_iter()
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            std::fs::remove_file(&path).ok()?;
            serde_json::from_str(&text).ok()
        })
        .collect()
}

/// Drops requests left for a window that is gone: an old "turn the microphone on" must never
/// reach a new one.
pub fn clear_requests(data_dir: &Path) {
    // Pictures nobody came for are in the same folder.
    let entries = std::fs::read_dir(request_dir(data_dir));
    for entry in entries.into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(entry.path());
    }
}

fn settings(data_dir: &Path) -> std::io::Result<Map<String, Value>> {
    match std::fs::read_to_string(data_dir.join(SETTINGS)) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error),
    }
}

/// The Voice section's saved choices; a choice never made is left out.
pub fn saved_voice(data_dir: &Path) -> std::io::Result<Value> {
    Ok(settings(data_dir)?
        .remove("voice")
        .unwrap_or_else(|| Value::Object(Map::new())))
}

/// Saves the Voice choices in `change` (not the switch itself: it always starts off).
pub fn save_voice(data_dir: &Path, change: &VoiceChange) -> std::io::Result<()> {
    let values = change.saved();
    if values.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(data_dir)?;
    let mut saved = settings(data_dir)?;
    let voice = saved
        .entry("voice")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(voice) = voice.as_object_mut() else {
        return Err(std::io::Error::other("the saved voice settings are broken"));
    };
    for (key, value) in values {
        voice.insert(key.to_owned(), value);
    }
    std::fs::write(
        data_dir.join(SETTINGS),
        serde_json::to_string_pretty(&saved)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_is_read_only_while_its_window_runs() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_state(dir.path()).is_none());
        let mut state = WindowState {
            pid: std::process::id(),
            tab: "chat".into(),
            ..Default::default()
        };
        write_state(dir.path(), &state).unwrap();
        assert_eq!(read_state(dir.path()), Some(state.clone()));
        state.pid = u32::MAX;
        write_state(dir.path(), &state).unwrap();
        assert!(read_state(dir.path()).is_none());
        remove_state(dir.path());
        assert!(!dir.path().join(STATE).exists());
    }

    #[test]
    fn requests_arrive_once_in_order_and_can_be_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let stop = Request::Stop {
            what: StopWhat::Answer,
        };
        let on = Request::Voice(VoiceChange {
            on: Some(true),
            ..Default::default()
        });
        push_request(dir.path(), &stop).unwrap();
        push_request(dir.path(), &on).unwrap();
        assert!(has_requests(dir.path()));
        assert_eq!(take_requests(dir.path()), [stop.clone(), on]);
        assert!(!has_requests(dir.path()));
        push_request(dir.path(), &stop).unwrap();
        clear_requests(dir.path());
        assert!(take_requests(dir.path()).is_empty());
    }

    #[test]
    fn voice_choices_are_saved_beside_the_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS),
            r#"{"theme":"dark","voice":{"listen":true}}"#,
        )
        .unwrap();
        let change = VoiceChange {
            on: Some(true),
            speak: Some(false),
            pause_ms: Some(900),
            ..Default::default()
        };
        save_voice(dir.path(), &change).unwrap();
        assert_eq!(
            saved_voice(dir.path()).unwrap(),
            serde_json::json!({"listen": true, "speak": false, "silence_ms": 900})
        );
        assert_eq!(settings(dir.path()).unwrap()["theme"], "dark");
    }
}
