//! "Keep loaded N minutes": each tab's model is unloaded once it has gone unused for the
//! time set in its Tools menu (`slimllm_core::keep_loaded`; 0, the default,
//! means never). It unloads through the same actions as the buttons.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use slimllm_core::keep_loaded::{KeepLoaded, MAX_MINUTES};
use slimllm_image::ops_types::State as ImageStatusState;

use crate::image_state::ImageAction;
use crate::state::{Action, GuiState};
use crate::theme;

/// How often the timers are looked at while one of them is running.
pub(crate) const LOOK: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Chat,
    Images,
    Audio,
}

const TABS: [Tab; 3] = [Tab::Chat, Tab::Images, Tab::Audio];

#[derive(Debug, Default)]
pub struct IdleUnload {
    pub(crate) keep: KeepLoaded,
    /// Where the values are saved; `None` (tests, screenshots) keeps them in memory.
    data_dir: Option<PathBuf>,
    read_at: Option<Instant>,
    /// When each tab's model was last in use (or not loaded), in [`TABS`] order.
    used: [Option<Instant>; 3],
    /// The engine's request counters at the last look: a change means somebody used the
    /// chat model, from this window or from another program.
    chat_requests: Option<String>,
    chat_used_elsewhere: bool,
    /// What is being typed in a box.
    typing: Option<(Tab, String)>,
}

impl IdleUnload {
    pub(crate) fn open(data_dir: &Path) -> Self {
        Self {
            keep: KeepLoaded::load(data_dir),
            data_dir: Some(data_dir.to_path_buf()),
            ..Self::default()
        }
    }

    fn minutes(&self, tab: Tab) -> u32 {
        match tab {
            Tab::Chat => self.keep.chat,
            Tab::Images => self.keep.images,
            Tab::Audio => self.keep.audio,
        }
    }

    /// A new value starts its wait afresh, so shortening it never unloads at once.
    pub(crate) fn set(&mut self, tab: Tab, minutes: u32) {
        // Another tab's value may have been changed over MCP since the last read.
        if let Some(dir) = &self.data_dir {
            self.keep = KeepLoaded::load(dir);
        }
        let minutes = minutes.min(MAX_MINUTES);
        match tab {
            Tab::Chat => self.keep.chat = minutes,
            Tab::Images => self.keep.images = minutes,
            Tab::Audio => self.keep.audio = minutes,
        }
        self.used[tab as usize] = None;
        if let Some(dir) = &self.data_dir
            && let Err(error) = self.keep.save(dir)
        {
            tracing::warn!(%error, "could not save the keep-loaded minutes");
        }
    }

    /// Takes a number still being typed when the Tools menu closed around it.
    pub(crate) fn finish_typing(&mut self) {
        if let Some((tab, text)) = self.typing.take() {
            self.set(tab, text.parse().unwrap_or(0));
        }
    }

    /// Picks up a value set over MCP.
    fn reread(&mut self, now: Instant) {
        let Some(dir) = &self.data_dir else { return };
        if self
            .read_at
            .is_some_and(|at| now.saturating_duration_since(at) < LOOK)
        {
            return;
        }
        self.read_at = Some(now);
        let keep = KeepLoaded::load(dir);
        for tab in TABS {
            let before = self.minutes(tab);
            let after = match tab {
                Tab::Chat => keep.chat,
                Tab::Images => keep.images,
                Tab::Audio => keep.audio,
            };
            if before != after {
                self.used[tab as usize] = None;
            }
        }
        self.keep = keep;
    }

    /// The engine's request counters, as `RouterClient::activity` gives them.
    pub(crate) fn on_chat_requests(&mut self, busy: bool, seen: String) {
        if busy || self.chat_requests.as_ref().is_some_and(|old| *old != seen) {
            self.chat_used_elsewhere = true;
        }
        self.chat_requests = Some(seen);
    }
}

impl GuiState {
    /// The chat model to watch for use by others, when Chat has a time set.
    pub(crate) fn idle_watched_model(&self) -> Option<String> {
        (self.idle.keep.chat > 0 && self.chat_engine_is_ours())
            .then(|| self.unload_target())
            .flatten()
    }

    /// An engine on this PC that the app may unload from; a server over the network is
    /// someone else's.
    fn chat_engine_is_ours(&self) -> bool {
        self.own_engine && crate::backend::exit::is_local(&self.settings.base_url)
    }

    fn model_loaded(&self, tab: Tab) -> bool {
        match tab {
            Tab::Chat => self.chat_engine_is_ours() && self.unload_target().is_some(),
            Tab::Images => self.image.loaded(),
            #[cfg(feature = "audio")]
            Tab::Audio => {
                self.audio.loaded_model.is_some()
                    && self
                        .audio
                        .lease
                        .as_ref()
                        .is_none_or(|lease| lease.pid == std::process::id())
            }
            #[cfg(not(feature = "audio"))]
            Tab::Audio => false,
        }
    }

    fn model_in_use(&mut self, tab: Tab) -> bool {
        match tab {
            Tab::Chat => {
                let elsewhere = std::mem::take(&mut self.idle.chat_used_elsewhere);
                #[cfg(feature = "voice")]
                let voice = self.voice.ui.is_some();
                #[cfg(not(feature = "voice"))]
                let voice = false;
                elsewhere
                    || voice
                    || self.model_status.as_deref() == Some("loading")
                    || self.unload_blocked().is_some()
            }
            Tab::Images => {
                self.image.status.state != ImageStatusState::Idle
                    || self.image.unload_blocked().is_some()
            }
            #[cfg(feature = "audio")]
            Tab::Audio => self.audio.generating || self.audio.unload_blocked().is_some(),
            #[cfg(not(feature = "audio"))]
            Tab::Audio => false,
        }
    }

    fn unload_action(&mut self, tab: Tab) -> Option<Action> {
        match tab {
            Tab::Chat => self.request_unload(),
            Tab::Images => Some(Action::Image(ImageAction::Unload)),
            #[cfg(feature = "audio")]
            Tab::Audio => self.audio.request_unload(),
            #[cfg(not(feature = "audio"))]
            Tab::Audio => None,
        }
    }

    /// The unloads that are due, and when to look again (`None`: no timer is running).
    pub(crate) fn idle_step(&mut self, now: Instant) -> (Vec<Action>, Option<Duration>) {
        self.idle.reread(now);
        let mut actions = Vec::new();
        let mut again = None;
        for tab in TABS {
            let minutes = self.idle.minutes(tab);
            let loaded = minutes > 0 && self.model_loaded(tab);
            if loaded {
                again = Some(LOOK);
            }
            if !loaded || self.model_in_use(tab) {
                self.idle.used[tab as usize] = Some(now);
                continue;
            }
            let since = *self.idle.used[tab as usize].get_or_insert(now);
            let limit = Duration::from_secs(u64::from(minutes) * 60);
            if now.saturating_duration_since(since) >= limit {
                actions.extend(self.unload_action(tab));
                // If the unload fails, the next try is a full wait away.
                self.idle.used[tab as usize] = Some(now);
            }
        }
        (actions, again)
    }
}

pub(crate) fn box_id(tab: Tab) -> egui::Id {
    egui::Id::unique(("keep-loaded", tab as usize))
}

/// Shows a Tools menu that stays open while the box in it is used, and takes the number in
/// it when the menu is closed.
pub(crate) fn tools_popup(
    menu: egui::Popup<'_>,
    state: &mut GuiState,
    contents: impl FnOnce(&mut egui::Ui, &mut GuiState),
) {
    let shown = menu
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| contents(ui, state));
    if shown.is_none() {
        state.idle.finish_typing();
    }
}

/// The row in the Tools menu. The value is taken when the box is left or Enter is
/// pressed, so typing "15" never counts as 1 on the way.
pub(crate) fn keep_loaded_row(ui: &mut egui::Ui, state: &mut GuiState, tab: Tab) {
    let hover = "Minutes without use before the model is unloaded by itself. 0 keeps it \
                 loaded until you press Unload.";
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::muted(ui, "Keep loaded"));
        let mut text = match &state.idle.typing {
            Some((typing, text)) if *typing == tab => text.clone(),
            _ => state.idle.minutes(tab).to_string(),
        };
        let edit = ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .id(box_id(tab))
                    .char_limit(5)
                    .align(egui::Align2::CENTER_CENTER)
                    .min_size(egui::vec2(0.0, ui.spacing().interact_size.y))
                    .desired_width(48.0),
            )
            .on_hover_text(hover);
        text.retain(|c| c.is_ascii_digit());
        if edit.has_focus() {
            state.idle.typing = Some((tab, text));
        } else if edit.lost_focus() || matches!(&state.idle.typing, Some((t, _)) if *t == tab) {
            state.idle.typing = None;
            state.idle.set(tab, text.parse().unwrap_or(0));
        }
        let unit = if state.idle.minutes(tab) == 0 {
            "min (0 = always)"
        } else {
            "min after use"
        };
        ui.label(theme::muted(ui, unit)).on_hover_text(hover);
    });
}

#[cfg(test)]
#[path = "idle_unload_tests.rs"]
mod tests;
