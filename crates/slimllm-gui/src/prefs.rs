//! Window settings that survive a restart: light/dark theme, the last model, which side
//! panels are open, and the Internet button. Kept in `gui_settings.json` in the data
//! folder; a missing or broken file just means the defaults.

use std::path::{Path, PathBuf};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::state::{GuiState, Tool};

const FILE: &str = "gui_settings.json";

#[path = "pane_widths.rs"]
mod pane_widths;
pub use pane_widths::{PaneWidths, apply_resets, edge_drag_ended, remember_width, right_pane};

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
    /// The Assistant tab's character.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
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
            avatar: None,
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
    if let Some(avatar) = &change.avatar {
        state.avatar.refresh();
        state.avatar.choose(Some(avatar.clone()));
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
            avatar: state.avatar.chosen.clone(),
        }
    }

    /// Reads the file; defaults if it is missing or unreadable.
    pub fn load(data_dir: &Path) -> Self {
        let Some(mut prefs) = std::fs::read_to_string(data_dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
        else {
            return Self::default();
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
        state.internet = self.internet;
        if let Some(model) = self.image_model.as_ref().filter(|m| !m.trim().is_empty()) {
            state.image.chosen_model = Some(model.clone());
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
        let path: PathBuf = data_dir.join(FILE);
        if let Err(error) = std::fs::write(&path, text) {
            tracing::warn!("cannot save {}: {error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Prefs::load(dir.path()), Prefs::default());
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(Prefs::load(dir.path()), Prefs::default());
    }

    #[test]
    fn older_settings_restore_the_right_panel_and_save_the_fix() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), r#"{"show_side":false}"#).unwrap();

        let prefs = Prefs::load(dir.path());
        assert!(prefs.show_side);
        assert!(prefs.side_fix_101);

        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join(FILE)).unwrap()).unwrap();
        assert_eq!(saved["show_side"], true);
        assert_eq!(saved["side_fix_101"], true);
    }

    #[test]
    fn a_saved_hidden_panel_stays_hidden_after_the_fix() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            r#"{"show_side":false,"side_fix_101":true}"#,
        )
        .unwrap();

        let prefs = Prefs::load(dir.path());
        assert!(!prefs.show_side);
        assert!(prefs.side_fix_101);
    }

    #[test]
    fn saved_settings_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = Prefs {
            theme: "dark".into(),
            model: Some("chimera".into()),
            show_chats: false,
            show_side: true,
            side_fix_101: true,
            internet: true,
            tool: "audio".into(),
            audio_confirm_unload: Some(false),
            voice: VoicePrefs::default(),
            window: Some(WindowPrefs {
                width: 1280.0,
                height: 800.0,
                maximized: false,
            }),
            panes: PaneWidths {
                chats: Some(300.0),
                audio_left: Some(350.0),
                images_list: Some(250.0),
                chat_side: Some(360.0),
                audio_side: Some(370.0),
                images_side: Some(380.0),
                assistant_left: Some(500.0),
                assistant_side: None,
            },
            image_model: Some("z-image".into()),
            avatar: Some("Kyle".into()),
        };
        prefs.save(dir.path());
        assert_eq!(Prefs::load(dir.path()), prefs);
    }

    #[test]
    fn pane_widths_are_saved_and_broken_ones_ignored() {
        use crate::theme::{AUDIO_LEFT_MAX, AUDIO_LEFT_MIN, LEFT_WIDTH, SIDE_MAX, SIDE_MIN};
        let dir = tempfile::tempdir().unwrap();
        let settings = slimllm_core::client::ClientSettings {
            base_url: "http://localhost".into(),
            api_key: None,
            model: None,
        };
        // A dragged width comes back after a restart.
        let mut state = GuiState::new(settings.clone());
        state.pane_widths.chats = Some(333.0);
        state.pane_widths.audio_left = Some(380.0);
        Prefs::capture(&state, &egui::Context::default()).save(dir.path());
        let mut restored = GuiState::new(settings.clone());
        Prefs::load(dir.path()).apply(&mut restored, &egui::Context::default());
        assert_eq!(restored.pane_widths.chats, Some(333.0));
        assert_eq!(restored.pane_widths.audio_left, Some(380.0));
        // Out-of-range or nonsense widths are dropped; the pane opens at the default.
        std::fs::write(
            dir.path().join(FILE),
            r#"{"panes":{"chats":5000.0,"audio_left":-3.0}}"#,
        )
        .unwrap();
        let mut broken = GuiState::new(settings.clone());
        Prefs::load(dir.path()).apply(&mut broken, &egui::Context::default());
        assert_eq!(broken.pane_widths, PaneWidths::default());
        std::fs::write(dir.path().join(FILE), r#"{"panes":{"chats":"wide"}}"#).unwrap();
        assert_eq!(Prefs::load(dir.path()), Prefs::default());
        // The left panes share one default, inside both panes' limits.
        assert_eq!(
            PaneWidths::open_width(None, SIDE_MIN, SIDE_MAX, LEFT_WIDTH),
            LEFT_WIDTH
        );
        assert_eq!(
            PaneWidths::open_width(None, AUDIO_LEFT_MIN, AUDIO_LEFT_MAX, LEFT_WIDTH),
            LEFT_WIDTH
        );
        assert_eq!(
            PaneWidths::open_width(Some(f32::NAN), SIDE_MIN, SIDE_MAX, LEFT_WIDTH),
            LEFT_WIDTH
        );
        assert_eq!(
            PaneWidths::open_width(Some(200.0), SIDE_MIN, SIDE_MAX, LEFT_WIDTH),
            200.0
        );
    }

    #[test]
    fn audio_tool_is_kept_in_gui_settings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), r#"{"tool":"audio"}"#).unwrap();
        let prefs = Prefs::load(dir.path());
        let saved = serde_json::to_value(prefs).unwrap();
        assert_eq!(saved["tool"], "audio");
    }

    #[test]
    fn older_and_unknown_tool_values_default_to_chat() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), r#"{"theme":"dark"}"#).unwrap();
        let old = Prefs::load(dir.path());
        assert_eq!(old.tool, "chat");
        std::fs::write(dir.path().join(FILE), r#"{"tool":"video"}"#).unwrap();
        let mut state = GuiState::new(slimllm_core::client::ClientSettings {
            base_url: "http://localhost".into(),
            api_key: None,
            model: None,
        });
        Prefs::load(dir.path()).apply(&mut state, &egui::Context::default());
        assert_eq!(state.tool, Tool::Chat);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn the_last_tool_and_confirm_preference_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = GuiState::new(slimllm_core::client::ClientSettings {
            base_url: "http://localhost".into(),
            api_key: None,
            model: None,
        });
        state.audio.enabled = true;
        state.audio.confirm_unload = false;
        state.select_tool(Tool::Audio);
        let prefs = Prefs::capture(&state, &egui::Context::default());
        prefs.save(dir.path());
        let mut restored = GuiState::new(state.settings.clone());
        restored.audio.enabled = true;
        Prefs::load(dir.path()).apply(&mut restored, &egui::Context::default());
        assert_eq!(restored.tool, Tool::Audio);
        assert!(!restored.audio.confirm_unload);
    }
}
