//! Narrator manager state and backend requests.

use std::path::PathBuf;

use slimllm_audio::narrators::{AccentTag, GenderTag, Narrator};

use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::audio_state::{AudioAction, AudioState};
use crate::state::Action;

#[derive(Clone, Debug, PartialEq)]
pub enum NarratorAction {
    AddPreset {
        name: String,
        engine: String,
        preset: String,
    },
    PickClip {
        name: String,
        engine: String,
    },
    AddClip {
        name: String,
        engine: String,
        path: PathBuf,
    },
    PickPrompt {
        name: String,
        engine: String,
    },
    AddPrompt {
        name: String,
        engine: String,
        path: PathBuf,
    },
    Update {
        old_name: String,
        narrator: Narrator,
    },
    Delete {
        name: String,
    },
}

#[derive(Debug)]
pub enum NarratorReply {
    Changed {
        narrators: Vec<Narrator>,
        selected: Option<String>,
        error: Option<String>,
    },
}

/// How the right bar orders the usable narrators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NarratorSort {
    #[default]
    Name,
    Gender,
    Accent,
}

/// Where a narrator's voice comes from: one of the model's own voices, or the user's clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceKind {
    BuiltIn,
    MyVoice,
}

impl VoiceKind {
    pub fn of(narrator: &Narrator) -> Self {
        match narrator.voice {
            slimllm_audio::traits::VoiceRef::Clip { .. } => Self::MyVoice,
            _ => Self::BuiltIn,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AudioNarratorState {
    pub search: String,
    pub sort: NarratorSort,
    pub narrators: Vec<Narrator>,
    pub loaded_engine: Option<String>,
    pub presets: Vec<String>,
    pub accent_filter: Option<AccentTag>,
    pub gender_filter: Option<GenderTag>,
    pub kind_filter: Option<VoiceKind>,
    pub manager_open: bool,
    pub new_name: String,
    pub new_preset: Option<String>,
    pub selected: Option<String>,
    pub draft: Option<Narrator>,
    pub message: Option<String>,
    /// Engine of the speech model chosen in the Model dropdown: only its narrators are listed,
    /// even before it is loaded. `None` falls back to the loaded engine.
    pub shown_engine: Option<String>,
    /// The narrator last clicked in the right bar: text opened next gets it on every line.
    pub picked: Option<String>,
}

impl AudioNarratorState {
    /// Narrators of the chosen speech model only (else the loaded one); other models' narrators
    /// never show.
    pub fn usable(&self) -> Vec<&Narrator> {
        let Some(engine) = self
            .shown_engine
            .as_deref()
            .or(self.loaded_engine.as_deref())
        else {
            return Vec::new();
        };
        self.narrators
            .iter()
            .filter(|n| n.engine == engine)
            .collect()
    }

    /// The picked narrator, if the chosen speech model has it.
    pub fn picked_usable(&self) -> Option<&str> {
        let picked = self.picked.as_deref()?;
        self.usable()
            .into_iter()
            .find(|narrator| narrator.name == picked)
            .map(|narrator| narrator.name.as_str())
    }

    /// Usable narrators after the search and the accent and gender choices, in the chosen order.
    pub fn visible(&self) -> Vec<&Narrator> {
        let needle = self.search.trim().to_lowercase();
        let mut list: Vec<&Narrator> = self
            .usable()
            .into_iter()
            .filter(|n| needle.is_empty() || n.name.to_lowercase().contains(&needle))
            .filter(|n| self.accent_filter.is_none_or(|filter| n.accent == filter))
            .filter(|n| self.gender_filter.is_none_or(|filter| n.gender == filter))
            .filter(|n| {
                self.kind_filter
                    .is_none_or(|filter| VoiceKind::of(n) == filter)
            })
            .collect();
        match self.sort {
            NarratorSort::Name => list.sort_by_key(|n| n.name.to_lowercase()),
            NarratorSort::Gender => list.sort_by_key(|n| (n.gender as u8, n.name.to_lowercase())),
            NarratorSort::Accent => list.sort_by_key(|n| (n.accent as u8, n.name.to_lowercase())),
        }
        list
    }

    pub fn is_selectable(&self, name: &str) -> bool {
        self.narrators
            .iter()
            .find(|narrator| narrator.name == name)
            .is_some_and(|narrator| narrator.selectable_for(self.loaded_engine.as_deref()))
    }

    pub fn set_engine(&mut self, engine: Option<String>, presets: Vec<String>) {
        self.loaded_engine = engine;
        self.presets = presets;
        if self
            .new_preset
            .as_ref()
            .is_none_or(|preset| !self.presets.contains(preset))
        {
            self.new_preset = self.presets.first().cloned();
        }
    }

    pub fn select(&mut self, name: Option<&str>) {
        self.selected = name.map(str::to_owned);
        self.draft = self
            .selected
            .as_deref()
            .and_then(|selected| self.narrators.iter().find(|item| item.name == selected))
            .cloned();
    }

    pub fn request_add_preset(&mut self) -> Option<NarratorAction> {
        let Some(engine) = self.loaded_engine.clone() else {
            self.message = Some("Load an Audio model first.".into());
            return None;
        };
        let Some(preset) = self.new_preset.clone() else {
            self.message = Some("The loaded engine has no voice presets.".into());
            return None;
        };
        self.new_narrator_name()
            .map(|name| NarratorAction::AddPreset {
                name,
                engine,
                preset,
            })
    }

    pub fn request_pick_clip(&mut self) -> Option<NarratorAction> {
        self.request_pick(|name, engine| NarratorAction::PickClip { name, engine })
    }

    pub fn request_add_clip(&mut self, path: PathBuf) -> Option<NarratorAction> {
        self.request_add_file(path, |name, engine, path| NarratorAction::AddClip {
            name,
            engine,
            path,
        })
    }

    pub fn request_pick_prompt(&mut self) -> Option<NarratorAction> {
        self.request_pick(|name, engine| NarratorAction::PickPrompt { name, engine })
    }

    pub fn request_add_prompt(&mut self, path: PathBuf) -> Option<NarratorAction> {
        self.request_add_file(path, |name, engine, path| NarratorAction::AddPrompt {
            name,
            engine,
            path,
        })
    }

    pub fn request_update(&mut self) -> Option<NarratorAction> {
        let Some(old_name) = self.selected.clone() else {
            self.message = Some("Choose a narrator first.".into());
            return None;
        };
        let Some(narrator) = self.draft.clone() else {
            self.message = Some("Choose a narrator first.".into());
            return None;
        };
        Some(NarratorAction::Update { old_name, narrator })
    }

    pub fn request_delete(&mut self) -> Option<NarratorAction> {
        let Some(name) = self.selected.clone() else {
            self.message = Some("Choose a narrator first.".into());
            return None;
        };
        Some(NarratorAction::Delete { name })
    }

    pub fn on_reply(&mut self, reply: NarratorReply) {
        match reply {
            NarratorReply::Changed {
                narrators,
                selected,
                error,
            } => {
                self.narrators = narrators;
                self.select(selected.as_deref());
                self.message = error;
            }
        }
    }

    fn request_pick(
        &mut self,
        make: impl FnOnce(String, String) -> NarratorAction,
    ) -> Option<NarratorAction> {
        let Some(engine) = self.loaded_engine.clone() else {
            self.message = Some("Load an Audio model first.".into());
            return None;
        };
        self.new_narrator_name().map(|name| make(name, engine))
    }

    fn request_add_file(
        &mut self,
        path: PathBuf,
        make: impl FnOnce(String, String, PathBuf) -> NarratorAction,
    ) -> Option<NarratorAction> {
        let Some(engine) = self.loaded_engine.clone() else {
            self.message = Some("Load an Audio model first.".into());
            return None;
        };
        self.new_narrator_name()
            .map(|name| make(name, engine, path))
    }

    fn new_narrator_name(&mut self) -> Option<String> {
        let name = self.new_name.trim();
        if name.is_empty() {
            self.message = Some("Enter a narrator name first.".into());
            return None;
        }
        Some(name.to_owned())
    }
}

impl AudioState {
    pub fn request_narrator_action(&mut self, action: NarratorAction) -> Option<Action> {
        let guard = match &action {
            NarratorAction::Delete { .. } => Some(GuardedOperation::DeleteNarrator),
            NarratorAction::Update { old_name, narrator } => {
                let current = self
                    .narrators
                    .narrators
                    .iter()
                    .find(|item| item.name == *old_name);
                current
                    .is_some_and(|current| {
                        current.name != narrator.name || synthesis_changed(current, narrator)
                    })
                    .then_some(GuardedOperation::ChangeNarratorVoice)
            }
            _ => None,
        };
        if let Some(operation) = guard
            && let Some(reason) = blocked_reason(self, operation)
        {
            self.narrators.message = Some(reason.into());
            return None;
        }
        if self.busy {
            self.narrators.message = Some("Wait for the current Audio operation".into());
            return None;
        }
        self.busy = true;
        self.narrators.message = None;
        Some(Action::Audio(AudioAction::Narrator(action)))
    }
}

fn synthesis_changed(current: &Narrator, updated: &Narrator) -> bool {
    current.engine != updated.engine
        || current.voice != updated.voice
        || current.speed != updated.speed
        || current.pitch_semitones != updated.pitch_semitones
        || current.style != updated.style
}

#[cfg(test)]
#[path = "audio_narr_tests.rs"]
mod tests;
