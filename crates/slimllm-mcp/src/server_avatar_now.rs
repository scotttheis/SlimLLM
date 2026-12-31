//! What `avatar_get` reports, and the looking up `avatar_set` shares with it.

use std::path::Path;

use rmcp::model::CallToolResult;
use serde_json::json;
use slimllm_core::gestures::{IDS, MOODS};
use slimllm_core::panes::{self, ViewChange};
use slimllm_core::personalities::{DEFAULT, Personalities};
use slimllm_core::window;

use crate::server::SlimServer;
use crate::server_window::{failed, said};

/// The avatar's own switched-off gestures, which a personality may override.
fn avatar_off(view: &ViewChange, avatar: Option<&str>) -> Vec<String> {
    let own = avatar.and_then(|name| view.gestures_by.as_ref()?.get(name));
    own.or(view.gestures_off.as_ref())
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn saved_off(data_dir: &Path, avatar: Option<&str>) -> Vec<String> {
    panes::view(data_dir)
        .map(|view| avatar_off(&view, avatar))
        .unwrap_or_default()
}

pub(crate) fn gesture_at(name: &str) -> Option<usize> {
    IDS.iter().position(|known| *known == name)
}

/// Refuses a name that is not in the avatars folder.
pub(crate) fn known(data_dir: &Path, name: &str) -> Result<(), String> {
    let avatars = slimllm_core::avatars::list(data_dir);
    if avatars.iter().any(|avatar| avatar == name) {
        return Ok(());
    }
    let list = if avatars.is_empty() {
        "none".to_owned()
    } else {
        avatars.join(", ")
    };
    Err(format!(
        "Nothing was changed: no avatar named '{name}'; known: {list}"
    ))
}

impl SlimServer {
    pub(crate) fn avatar_now(&self, remote: bool) -> CallToolResult {
        let dir = self.ctx.paths.data_dir();
        let view = match panes::view(dir) {
            Ok(view) => view,
            Err(error) => return failed(format!("Could not read the settings: {error}")),
        };
        let chosen = view.avatar.clone().filter(|name| !name.is_empty());
        let now = window::read_state(dir).map(|w| w.avatar);
        let name = chosen.as_deref().unwrap_or("none");
        let line = match &now {
            None => format!("Avatar: {name}. No window is open."),
            Some(now) => match &now.error {
                Some(error) => format!("Avatar: {name}, not shown: {error}"),
                None if now.talking => format!("Avatar: {name} ({}, talking).", now.state),
                None if now.paused => format!("Avatar: {name} ({}, paused).", now.state),
                None => format!("Avatar: {name} ({}).", now.state),
            },
        };
        // The folder's path holds the user's name, so a network caller is not told it.
        let folder = (!remote).then(|| slimllm_core::avatars::folder(dir));
        let casts = view.gesture_casts.clone().unwrap_or_default();
        let cast = chosen.as_ref().and_then(|name| casts.get(name));
        let book = match Personalities::load(dir) {
            Ok(book) => book,
            Err(error) => return failed(error.to_string()),
        };
        let own = book.of(chosen.as_deref());
        let off = own.and_then(|p| p.gestures_off.clone()).map_or_else(
            || avatar_off(&view, chosen.as_deref()),
            |off| off.into_iter().collect(),
        );
        said(
            line,
            json!({
                "avatar": chosen,
                "avatars": slimllm_core::avatars::list(dir),
                "avatars_folder": folder,
                "gestures": IDS,
                "moods": MOODS,
                "background": crate::server_background::report(dir, remote),
                "gesture_cast": cast.map_or("both", String::as_str),
                "gestures_off": off,
                "personality": own.map_or(DEFAULT, |p| p.name.as_str()),
                "voice": book.voice(chosen.as_deref()),
                "personalities": book.list,
                "window": now,
            }),
        )
    }
}
