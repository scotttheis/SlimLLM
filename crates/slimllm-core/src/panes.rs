//! The desktop app's side-pane widths, as far as the app and the MCP tool `reset_pane_widths`
//! share them: which saved widths belong to which tab, and how to put one tab's back to the
//! default. The widths live under `panes` in `<data_dir>/gui_settings.json`.
//!
//! An open window keeps its widths in memory, so besides editing the file a reset leaves a
//! small request file that the window picks up on its next frame.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

const SETTINGS: &str = "gui_settings.json";

/// A tab with side panes. Voice is a section of Chat's right pane, so it shares Chat's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneTab {
    Chat,
    Voice,
    Audio,
    Images,
    Assistant,
}

impl PaneTab {
    /// The names under `panes` that hold this tab's widths.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Chat | Self::Voice => &["chats", "chat_side"],
            Self::Audio => &["audio_left", "audio_side"],
            Self::Images => &["images_list", "images_side"],
            Self::Assistant => &["assistant_left", "assistant_side"],
        }
    }
}

/// The tabs that own panes (Voice is inside Chat).
const OWNERS: [PaneTab; 4] = [
    PaneTab::Chat,
    PaneTab::Audio,
    PaneTab::Images,
    PaneTab::Assistant,
];

fn request_file(data_dir: &Path, tab: PaneTab) -> PathBuf {
    let name = match tab {
        PaneTab::Chat | PaneTab::Voice => "chat",
        PaneTab::Audio => "audio",
        PaneTab::Images => "images",
        PaneTab::Assistant => "assistant",
    };
    data_dir.join(format!("pane_reset_{name}"))
}

/// Removes `tab`'s saved widths (everything else in the file stays) and asks an open window
/// to do the same. A missing or unreadable settings file already means the defaults.
pub fn reset_saved(data_dir: &Path, tab: PaneTab) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join(SETTINGS);
    let settings = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    if let Some(mut settings) = settings
        && let Some(panes) = settings.get_mut("panes").and_then(Value::as_object_mut)
    {
        for key in tab.keys() {
            panes.remove(*key);
        }
        std::fs::write(&path, serde_json::to_string_pretty(&settings)?)?;
    }
    std::fs::write(request_file(data_dir, tab), "")
}

/// The resets asked for since the last call; each is reported once.
pub fn take_reset_requests(data_dir: &Path) -> Vec<PaneTab> {
    OWNERS
        .into_iter()
        .filter(|&tab| std::fs::remove_file(request_file(data_dir, tab)).is_ok())
        .collect()
}

/// Light/dark and which side panels show: the View tab's settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ViewChange {
    /// `system`, `light` or `dark`.
    pub theme: Option<String>,
    /// The panel on the left.
    pub show_chats: Option<bool>,
    /// The panel on the right.
    pub show_side: Option<bool>,
    /// `chat`, `audio`, `images` or `assistant`.
    pub tab: Option<String>,
    /// The Internet switch under Chat's box.
    pub internet: Option<bool>,
    /// Audio asks before unloading the chat model.
    pub ask_before_unloading: Option<bool>,
    /// The Assistant tab's character (`crate::avatars`); empty means none.
    pub avatar: Option<String>,
    /// The gestures (`crate::gestures`) that replies do not set off, for an avatar
    /// without its own list in `gestures_by`.
    pub gestures_off: Option<Vec<String>>,
    /// The same by avatar.
    pub gestures_by: Option<BTreeMap<String, Vec<String>>>,
    /// By avatar, which gestures (`crate::gestures::CASTS`) it uses; `both` when not here.
    pub gesture_casts: Option<BTreeMap<String, String>>,
    /// MCP wrote the personalities file; the open window reads it again. Not saved.
    pub personalities_changed: Option<bool>,
    /// As `personalities_changed`, for `background.json`.
    pub background_changed: Option<bool>,
    /// Expand (`true`) or collapse every tool call in the open window; not saved.
    pub tool_calls_open: Option<bool>,
    /// Open this saved chat in the open window; not saved.
    pub open_chat: Option<String>,
}

impl ViewChange {
    /// `newer`'s choices over these.
    fn then(self, newer: &Self) -> Self {
        Self {
            theme: newer.theme.clone().or(self.theme),
            show_chats: newer.show_chats.or(self.show_chats),
            show_side: newer.show_side.or(self.show_side),
            tab: newer.tab.clone().or(self.tab),
            internet: newer.internet.or(self.internet),
            ask_before_unloading: newer.ask_before_unloading.or(self.ask_before_unloading),
            avatar: newer.avatar.clone().or(self.avatar),
            gestures_off: newer.gestures_off.clone().or(self.gestures_off),
            gestures_by: newer.gestures_by.clone().or(self.gestures_by),
            gesture_casts: newer.gesture_casts.clone().or(self.gesture_casts),
            personalities_changed: newer.personalities_changed.or(self.personalities_changed),
            background_changed: newer.background_changed.or(self.background_changed),
            tool_calls_open: newer.tool_calls_open.or(self.tool_calls_open),
            open_chat: newer.open_chat.clone().or(self.open_chat),
        }
    }
}

/// The key in the settings file.
const GESTURES_OFF: &str = "avatar_gestures_off";
const GESTURE_CASTS: &str = "avatar_gesture_casts";
const GESTURES_BY: &str = "avatar_gestures_by";
const VIEW_REQUEST: &str = "view_request.json";

fn saved_settings(data_dir: &Path) -> std::io::Result<Value> {
    match std::fs::read_to_string(data_dir.join(SETTINGS)) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(Value::Object(Default::default()))
        }
        Err(error) => Err(error),
    }
}

/// The saved view settings, with the app's defaults for what was never saved.
pub fn view(data_dir: &Path) -> std::io::Result<ViewChange> {
    let saved = saved_settings(data_dir)?;
    let flag = |key| saved.get(key).and_then(Value::as_bool).unwrap_or(true);
    let theme = saved.get("theme").and_then(Value::as_str);
    Ok(ViewChange {
        theme: Some(theme.unwrap_or("system").to_owned()),
        show_chats: Some(flag("show_chats")),
        show_side: Some(flag("show_side")),
        tab: Some(
            saved
                .get("tool")
                .and_then(Value::as_str)
                .unwrap_or("chat")
                .to_owned(),
        ),
        internet: Some(saved.get("internet").and_then(Value::as_bool) == Some(true)),
        ask_before_unloading: saved.get("audio_confirm_unload").and_then(Value::as_bool),
        avatar: saved
            .get("avatar")
            .and_then(Value::as_str)
            .map(str::to_owned),
        gestures_off: Some(
            saved
                .get(GESTURES_OFF)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        ),
        gesture_casts: Some(
            saved
                .get(GESTURE_CASTS)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(name, cast)| Some((name.clone(), cast.as_str()?.to_owned())))
                .collect(),
        ),
        gestures_by: Some(
            saved
                .get(GESTURES_BY)
                .and_then(|by| serde_json::from_value(by.clone()).ok())
                .unwrap_or_default(),
        ),
        personalities_changed: None,
        background_changed: None,
        tool_calls_open: None,
        open_chat: None,
    })
}

/// Saves the given choices and asks an open window to take them. Returns what is now saved.
pub fn change_view(data_dir: &Path, change: &ViewChange) -> std::io::Result<ViewChange> {
    std::fs::create_dir_all(data_dir)?;
    let mut saved = saved_settings(data_dir)?;
    let Some(map) = saved.as_object_mut() else {
        return Err(std::io::Error::other(
            "the settings file is not a JSON object",
        ));
    };
    if let Some(theme) = &change.theme {
        map.insert("theme".into(), theme.clone().into());
    }
    if let Some(show) = change.show_chats {
        map.insert("show_chats".into(), show.into());
    }
    if let Some(show) = change.show_side {
        map.insert("show_side".into(), show.into());
    }
    if let Some(tab) = &change.tab {
        map.insert("tool".into(), tab.clone().into());
    }
    if let Some(on) = change.internet {
        map.insert("internet".into(), on.into());
    }
    if let Some(ask) = change.ask_before_unloading {
        map.insert("audio_confirm_unload".into(), ask.into());
    }
    if let Some(avatar) = &change.avatar {
        if avatar.is_empty() {
            map.remove("avatar");
        } else {
            map.insert("avatar".into(), avatar.clone().into());
        }
    }
    if let Some(off) = &change.gestures_off {
        map.insert(GESTURES_OFF.into(), off.clone().into());
    }
    if let Some(casts) = &change.gesture_casts {
        map.insert(GESTURE_CASTS.into(), serde_json::to_value(casts)?);
    }
    if let Some(by) = &change.gestures_by {
        map.insert(GESTURES_BY.into(), serde_json::to_value(by)?);
    }
    std::fs::write(
        data_dir.join(SETTINGS),
        serde_json::to_string_pretty(&saved)?,
    )?;
    let request = data_dir.join(VIEW_REQUEST);
    let pending = std::fs::read_to_string(&request)
        .ok()
        .and_then(|text| serde_json::from_str::<ViewChange>(&text).ok())
        .unwrap_or_default();
    std::fs::write(request, serde_json::to_string(&pending.then(change))?)?;
    view(data_dir)
}

/// Whether the window has a view change to pick up.
pub fn has_view_request(data_dir: &Path) -> bool {
    data_dir.join(VIEW_REQUEST).exists()
}

/// The change asked for since the last call, reported once.
pub fn take_view_request(data_dir: &Path) -> Option<ViewChange> {
    let request = data_dir.join(VIEW_REQUEST);
    let text = std::fs::read_to_string(&request).ok()?;
    std::fs::remove_file(&request).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_removes_only_that_tabs_widths_and_is_requested_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS),
            r#"{"theme":"dark","panes":{"chats":300,"chat_side":400,"audio_left":350,"images_list":200}}"#,
        )
        .unwrap();
        reset_saved(dir.path(), PaneTab::Voice).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS)).unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            saved,
            serde_json::json!({"theme":"dark","panes":{"audio_left":350,"images_list":200}})
        );
        assert_eq!(take_reset_requests(dir.path()), [PaneTab::Chat]);
        assert!(take_reset_requests(dir.path()).is_empty());
    }

    #[test]
    fn a_view_change_keeps_other_settings_and_is_requested_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS), r#"{"model":"m","theme":"dark"}"#).unwrap();
        let hide = ViewChange {
            show_side: Some(false),
            ..Default::default()
        };
        let light = ViewChange {
            theme: Some("light".into()),
            ..Default::default()
        };
        change_view(dir.path(), &hide).unwrap();
        let now = change_view(dir.path(), &light).unwrap();
        assert_eq!(now.theme.as_deref(), Some("light"));
        assert_eq!((now.show_chats, now.show_side), (Some(true), Some(false)));
        let text = std::fs::read_to_string(dir.path().join(SETTINGS)).unwrap();
        assert!(text.contains(r#""model": "m""#), "{text}");
        let asked = take_view_request(dir.path()).unwrap();
        assert_eq!(asked, hide.then(&light));
        assert!(take_view_request(dir.path()).is_none());
    }

    #[test]
    fn an_avatar_is_saved_and_an_empty_name_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        let choose = |name: &str| ViewChange {
            avatar: Some(name.into()),
            ..Default::default()
        };
        let now = change_view(dir.path(), &choose("Kyle")).unwrap();
        assert_eq!(now.avatar.as_deref(), Some("Kyle"));
        assert_eq!(change_view(dir.path(), &choose("")).unwrap().avatar, None);
    }

    #[test]
    fn a_missing_or_broken_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        reset_saved(dir.path(), PaneTab::Images).unwrap();
        assert!(!dir.path().join(SETTINGS).exists());
        std::fs::write(dir.path().join(SETTINGS), "not json").unwrap();
        reset_saved(dir.path(), PaneTab::Audio).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS)).unwrap();
        assert_eq!(text, "not json");
    }
}
