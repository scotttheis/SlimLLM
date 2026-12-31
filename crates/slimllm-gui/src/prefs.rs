//! Window settings that survive a restart: light/dark theme, the last model, which side
//! panels are open, and the Internet button. Kept in `gui_settings.json` in the data
//! folder. A missing file means the defaults; in a broken one only what cannot be read is lost,
//! and the file is kept as it was beside it.

use std::path::{Path, PathBuf};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::state::{GuiState, Tool};

const FILE: &str = "gui_settings.json";
/// The settings as they were when a part of them could not be read.
const KEPT: &str = "gui_settings.unreadable.json";

#[path = "pane_widths.rs"]
mod pane_widths;
pub use pane_widths::{
    PaneWidths, RIGHT_EDGES, apply_resets, edge_drag_ended, remember_width, right_pane,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// `system`, `light` or `dark`.
    pub theme: String,
    pub model: Option<String>,
    pub show_chats: bool,
    pub show_side: bool,
    /// One-time repair for settings saved by builds that hid the panel at a narrow size.
    pub side_fix_101: bool,
    /// The Internet button was on.
    pub internet: bool,
    /// Last active tool; unknown names are treated as Chat.
    pub tool: String,
    /// GUI override for `[audio] confirm_unload` when the config has no write helper.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_confirm_unload: Option<bool>,
    /// The Voice section's remembered choices (the Voice switch itself always starts off).
    pub voice: VoicePrefs,
    /// Where the window was when it was last open (its size, and whether it was maximized).
    pub window: Option<WindowPrefs>,
    /// Widths the side panes were dragged to.
    pub panes: PaneWidths,
    /// The picture model chosen in Images' right bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_model: Option<String>,
    /// The speech model chosen in Audio's right bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_model: Option<String>,
    /// The Assistant tab's character.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// That character stands still.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub avatar_paused: bool,
    /// It looks at the viewer, not at the mouse.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub avatar_ignores_mouse: bool,
    /// How the character is lit.
    pub avatar_lighting: crate::avatar_lighting::Lighting,
    /// The model that chats may not move it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub avatar_hands_off: bool,
    /// Gestures that replies do not set off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub avatar_gestures_off: Vec<String>,
    /// By avatar, the male gestures, the female ones or both.
    pub avatar_gesture_casts: std::collections::BTreeMap<String, String>,
    pub avatar_gestures_by: std::collections::BTreeMap<String, Vec<String>>,
    /// By avatar, the outfit it wears; its usual clothes are not written.
    pub avatar_outfits: std::collections::BTreeMap<String, String>,
    /// The Assistant tab's PERSONALITY and BACKGROUND groups that are closed.
    pub avatar_personality_folded: bool,
    pub avatar_background_folded: bool,
}

/// The window's size in points (without the title bar) and whether it was maximized.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPrefs {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl WindowPrefs {
    /// A size that is safe to open with; a broken saved one is ignored.
    pub fn usable(self) -> Option<Self> {
        let sane = |v: f32, lo: f32| v.is_finite() && (lo..=10_000.0).contains(&v);
        (sane(self.width, 480.0) && sane(self.height, 320.0)).then_some(self)
    }
}

/// What the Voice section remembers in `gui_settings.json`. Unknown fields are ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoicePrefs {
    pub listen: bool,
    pub speak: bool,
    /// Voice name; empty means the configured `[voice] voice`.
    pub voice: String,
    pub auto_send: bool,
    /// Empty means the system default (or the `[voice]` config).
    pub input_device: String,
    pub output_device: String,
    /// Silence that ends a sentence you speak, in milliseconds; 0 means the configured one.
    pub silence_ms: u32,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        Self {
            listen: true,
            speak: true,
            voice: String::new(),
            auto_send: true,
            input_device: String::new(),
            output_device: String::new(),
            silence_ms: 0,
        }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            model: None,
            show_chats: true,
            show_side: true,
            side_fix_101: false,
            internet: false,
            tool: "chat".into(),
            audio_confirm_unload: None,
            voice: VoicePrefs::default(),
            window: None,
            panes: PaneWidths::default(),
            image_model: None,
            audio_model: None,
            avatar: None,
            avatar_paused: false,
            avatar_gestures_off: Vec::new(),
            avatar_gesture_casts: Default::default(),
            avatar_gestures_by: Default::default(),
            avatar_outfits: Default::default(),
            avatar_ignores_mouse: false,
            avatar_lighting: Default::default(),
            avatar_hands_off: false,
            avatar_personality_folded: false,
            avatar_background_folded: true,
        }
    }
}

/// A change asked for over MCP (`view_settings`).
pub fn apply_view(
    change: &slimllm_core::panes::ViewChange,
    state: &mut GuiState,
    ctx: &egui::Context,
) -> Vec<crate::state::Action> {
    let mut actions = Vec::new();
    state.show_chats = change.show_chats.unwrap_or(state.show_chats);
    state.show_side = change.show_side.unwrap_or(state.show_side);
    if let Some(tab) = &change.tab {
        state.select_tool(Tool::from_preference(tab));
    }
    state.internet = change.internet.unwrap_or(state.internet);
    #[cfg(feature = "audio")]
    if let Some(ask) = change.ask_before_unloading {
        state.audio.confirm_unload = ask;
    }
    if change.personalities_changed == Some(true) {
        state.avatar.personas.reload();
    }
    if change.background_changed == Some(true) {
        state.avatar.background.reload();
    }
    if let Some(avatar) = &change.avatar {
        state.avatar.refresh();
        state.avatar.choose(Some(avatar.clone()));
    }
    if let Some(off) = &change.gestures_off {
        state.avatar_view.gestures.off = off.iter().cloned().collect();
    }
    if let Some(by) = &change.gestures_by {
        state.avatar_view.gestures.by = gesture_sets(by);
    }
    if let Some(casts) = &change.gesture_casts {
        state.avatar_view.gestures.casts.clone_from(casts);
    }
    state.ribbon.tools_open = change.tool_calls_open.or(state.ribbon.tools_open);
    if let Some(id) = &change.open_chat {
        // The Assistant tab shows the same conversation, so it can stay.
        if state.tool != Tool::Assistant {
            state.select_tool(Tool::Chat);
        }
        actions.push(crate::state::Action::Chats(
            crate::chats::ChatsAction::Open(id.clone()),
        ));
    }
    let theme = match change.theme.as_deref() {
        Some("light") => egui::ThemePreference::Light,
        Some("dark") => egui::ThemePreference::Dark,
        Some("system") => egui::ThemePreference::System,
        _ => return actions,
    };
    ctx.set_theme(theme);
    crate::theme::apply_preference(ctx);
    actions
}

fn theme_name(preference: egui::ThemePreference) -> &'static str {
    match preference {
        egui::ThemePreference::Light => "light",
        egui::ThemePreference::Dark => "dark",
        egui::ThemePreference::System => "system",
    }
}

impl Prefs {
    /// The settings as they are right now.
    pub fn capture(state: &GuiState, ctx: &egui::Context) -> Self {
        Self {
            theme: theme_name(ctx.options(|o| o.theme_preference)).into(),
            model: state.settings.model.clone(),
            show_chats: state.show_chats,
            show_side: state.show_side,
            side_fix_101: true,
            internet: state.internet,
            tool: state.tool.preference_name().into(),
            #[cfg(feature = "audio")]
            audio_confirm_unload: Some(state.audio.confirm_unload),
            #[cfg(not(feature = "audio"))]
            audio_confirm_unload: None,
            #[cfg(feature = "voice")]
            voice: state.voice.prefs.clone(),
            #[cfg(not(feature = "voice"))]
            voice: VoicePrefs::default(),
            window: None,
            panes: state.pane_widths,
            image_model: state.image.chosen_model.clone(),
            #[cfg(feature = "audio")]
            audio_model: state.audio.selected_model.clone(),
            #[cfg(not(feature = "audio"))]
            audio_model: None,
            avatar: state.avatar.chosen.clone(),
            avatar_paused: state.avatar_view.paused,
            avatar_ignores_mouse: state.avatar_view.ignore_mouse,
            avatar_lighting: state.avatar_view.lighting,
            avatar_hands_off: state.avatar_view.hands_off,
            avatar_gestures_off: state.avatar_view.gestures.off.iter().cloned().collect(),
            avatar_gesture_casts: state.avatar_view.gestures.casts.clone(),
            avatar_gestures_by: (state.avatar_view.gestures.by.iter())
                .map(|(name, off)| (name.clone(), off.iter().cloned().collect()))
                .collect(),
            avatar_outfits: state.avatar_view.worn.clone(),
            avatar_personality_folded: state.avatar.personality_folded,
            avatar_background_folded: state.avatar.background_ui.folded(),
        }
    }

    /// Reads the file; defaults for what is missing or unreadable.
    pub fn load(data_dir: &Path) -> Self {
        let Ok(bytes) = std::fs::read(data_dir.join(FILE)) else {
            return Self::default();
        };
        let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let mut prefs = match serde_json::from_slice::<Self>(text) {
            Ok(prefs) => prefs,
            Err(error) => {
                tracing::warn!("{FILE}: {error}; the rest is used, and it is kept as {KEPT}");
                if let Err(error) = std::fs::write(data_dir.join(KEPT), &bytes) {
                    tracing::warn!("cannot save {KEPT}: {error}");
                }
                return readable(text);
            }
        };
        if !prefs.side_fix_101 {
            prefs.show_side = true;
            prefs.side_fix_101 = true;
            prefs.save(data_dir);
        }
        prefs
    }

    /// Puts the saved settings in place. A saved model replaces the configured one.
    pub fn apply(&self, state: &mut GuiState, ctx: &egui::Context) {
        ctx.set_theme(match self.theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "dark" => egui::ThemePreference::Dark,
            _ => egui::ThemePreference::System,
        });
        if let Some(model) = self.model.as_ref().filter(|m| !m.trim().is_empty()) {
            state.settings.model = Some(model.clone());
        }
        state.show_chats = self.show_chats;
        state.show_side = self.show_side;
        state.pane_widths = self.panes.cleaned();
        state.avatar.choose(self.avatar.clone());
        state.avatar_view.paused = self.avatar_paused;
        state.avatar_view.ignore_mouse = self.avatar_ignores_mouse;
        state.avatar_view.lighting = self.avatar_lighting;
        state.avatar_view.hands_off = self.avatar_hands_off;
        state.avatar_view.gestures.off = self.avatar_gestures_off.iter().cloned().collect();
        state
            .avatar_view
            .gestures
            .casts
            .clone_from(&self.avatar_gesture_casts);
        state.avatar_view.gestures.by = gesture_sets(&self.avatar_gestures_by);
        state.avatar_view.worn.clone_from(&self.avatar_outfits);
        state.avatar.personality_folded = self.avatar_personality_folded;
        state
            .avatar
            .background_ui
            .set_folded(self.avatar_background_folded);
        state.internet = self.internet;
        if let Some(model) = self.image_model.as_ref().filter(|m| !m.trim().is_empty()) {
            state.image.chosen_model = Some(model.clone());
        }
        #[cfg(feature = "audio")]
        if self.audio_model.is_some() {
            state.audio.selected_model.clone_from(&self.audio_model);
        }
        let selected_tool = Tool::from_preference(&self.tool);
        #[cfg(feature = "audio")]
        {
            state.tool = if selected_tool == Tool::Audio && !state.audio.enabled {
                Tool::Chat
            } else {
                selected_tool
            };
        }
        #[cfg(not(feature = "audio"))]
        {
            state.tool = selected_tool;
        }
        #[cfg(feature = "audio")]
        if let Some(confirm) = self.audio_confirm_unload {
            state.audio.confirm_unload = confirm;
        }
        #[cfg(feature = "voice")]
        {
            state.voice.prefs = self.voice.clone();
        }
    }

    pub fn save(&self, data_dir: &Path) {
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        // Renamed into place: a crash never leaves half a file.
        let path: PathBuf = data_dir.join(FILE);
        let new = path.with_extension("json.new");
        let saved = std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &path));
        if let Err(error) = saved {
            tracing::warn!("cannot save {}: {error}", path.display());
        }
    }
}

#[cfg(test)]
#[path = "prefs_tests.rs"]
mod tests;

fn gesture_sets(
    saved: &std::collections::BTreeMap<String, Vec<String>>,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
    let sets = saved.iter();
    sets.map(|(name, off)| (name.clone(), off.iter().cloned().collect()))
        .collect()
}

/// The settings that can be read, one by one; the others are the defaults.
fn readable(text: &[u8]) -> Prefs {
    use serde_json::{Map, Value};
    let fits = |all: &Map<String, Value>| {
        serde_json::from_value::<Prefs>(Value::Object(all.clone())).is_ok()
    };
    let Ok(Value::Object(saved)) = serde_json::from_slice(text) else {
        return Prefs::default();
    };
    let mut good = Map::new();
    for (name, value) in saved {
        good.insert(name.clone(), value.clone());
        if fits(&good) {
            continue;
        }
        // Of a group, what can be read of it.
        good.insert(name.clone(), Value::Object(Map::new()));
        if !value.is_object() || !fits(&good) {
            good.remove(&name);
            continue;
        }
        for (inner, value) in value.as_object().into_iter().flatten() {
            let before = good[&name].clone();
            good[&name][inner] = value.clone();
            if !fits(&good) {
                good[&name] = before;
            }
        }
    }
    serde_json::from_value(Value::Object(good)).unwrap_or_default()
}
