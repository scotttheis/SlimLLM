//! Persisted narrator settings shared by the Audio GUI and generation worker.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::traits::VoiceRef;
use crate::worker::{NarratorSnapshot, NarratorSource};

pub use crate::narrators_import::{ClipCloneMode, clip_transcript_for_mode};

pub const NARRATOR_FORMAT_VERSION: u32 = 1;
const DEFAULT_COLOR: [u8; 4] = [112, 128, 144, 255];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccentTag {
    Us,
    Uk,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GenderTag {
    #[serde(rename = "m")]
    Male,
    #[serde(rename = "f")]
    Female,
    #[default]
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Narrator {
    pub name: String,
    pub engine: String,
    pub voice: VoiceRef,
    pub speed: f32,
    pub pitch_semitones: f32,
    #[serde(default)]
    pub style: Option<String>,
    pub color: [u8; 4],
    #[serde(default)]
    pub accent: AccentTag,
    #[serde(default)]
    pub gender: GenderTag,
}

impl Narrator {
    pub(super) fn new(name: String, engine: String, voice: VoiceRef) -> Self {
        Self {
            name,
            engine,
            voice,
            speed: 1.0,
            pitch_semitones: 0.0,
            style: None,
            color: DEFAULT_COLOR,
            accent: AccentTag::Other,
            gender: GenderTag::Other,
        }
    }

    /// The message shown beside a narrator that needs another speech engine.
    #[must_use]
    pub fn needs_engine(&self, loaded_engine: Option<&str>) -> Option<String> {
        (loaded_engine != Some(self.engine.as_str())).then(|| format!("needs {}", self.engine))
    }

    #[must_use]
    pub fn selectable_for(&self, loaded_engine: Option<&str>) -> bool {
        self.needs_engine(loaded_engine).is_none()
    }

    fn snapshot(&self) -> NarratorSnapshot {
        NarratorSnapshot {
            name: self.name.clone(),
            voice: self.voice.clone(),
            speed: self.speed,
            pitch_semitones: self.pitch_semitones,
            style: self.style.clone(),
        }
    }
}

/// The narrator collection stored at `<data_dir>/audio/narrators.json`.
#[derive(Clone, Debug)]
pub struct NarratorStore {
    pub(super) path: PathBuf,
    pub(super) narrators: Vec<Narrator>,
}

impl NarratorStore {
    /// Loads the store; a file that has not been created yet means an empty collection.
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("audio").join("narrators.json");
        let mut narrators = Vec::new();
        if let Some(loaded) = crate::narrators_io::read(&path)? {
            narrators.extend(loaded);
        }
        let store = Self { path, narrators };
        store.validate_loaded()?;
        Ok(store)
    }

    #[must_use]
    pub fn narrators(&self) -> &[Narrator] {
        &self.narrators
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Narrator> {
        self.narrators.iter().find(|narrator| narrator.name == name)
    }

    /// Return the engine requirement for worker-side checks.
    #[must_use]
    pub fn required_engine(&self, name: &str) -> Option<String> {
        self.get(name).map(|narrator| narrator.engine.clone())
    }

    /// Filters in store order. `None` leaves that tag unfiltered.
    #[must_use]
    pub fn filtered(&self, accent: Option<AccentTag>, gender: Option<GenderTag>) -> Vec<&Narrator> {
        self.narrators
            .iter()
            .filter(|narrator| accent.is_none_or(|tag| narrator.accent == tag))
            .filter(|narrator| gender.is_none_or(|tag| narrator.gender == tag))
            .collect()
    }

    #[must_use]
    pub fn selectable_for(&self, name: &str, loaded_engine: Option<&str>) -> bool {
        self.get(name)
            .is_some_and(|narrator| narrator.selectable_for(loaded_engine))
    }

    /// Rename the stored narrator. The active `Session` can follow with `Session::rename_narrator`.
    pub fn rename(&mut self, old_name: &str, new_name: &str) -> Result<bool> {
        let new_name = crate::narrators_io::valid_label(&self.path, new_name, "narrator name")?;
        let index = self
            .narrators
            .iter()
            .position(|narrator| narrator.name == old_name)
            .ok_or_else(|| {
                crate::narrators_io::import_error(
                    &self.path,
                    format!("narrator {old_name:?} was not found"),
                )
            })?;
        if self.narrators[index].name == new_name {
            return Ok(false);
        }
        if self.narrators.iter().enumerate().any(|(other, narrator)| {
            other != index && narrator.name.eq_ignore_ascii_case(&new_name)
        }) {
            return Err(crate::narrators_io::import_error(
                &self.path,
                format!("a narrator named {new_name:?} already exists"),
            ));
        }
        self.update_narrator(old_name, |narrator| {
            narrator.name = new_name;
            true
        })
    }

    /// Remove and return a narrator; the active `Session` can follow with `Session::delete_narrator`.
    pub fn delete(&mut self, name: &str) -> Result<Narrator> {
        let index = self
            .narrators
            .iter()
            .position(|narrator| narrator.name == name)
            .ok_or_else(|| {
                crate::narrators_io::import_error(
                    &self.path,
                    format!("narrator {name:?} was not found"),
                )
            })?;
        let removed = self.narrators.remove(index);
        if let Err(error) = self.save() {
            self.narrators.insert(index, removed.clone());
            return Err(error);
        }
        Ok(removed)
    }

    /// Change the voice, engine or style; `true` means generated lines should be staled.
    pub fn set_voice(
        &mut self,
        name: &str,
        engine: &str,
        voice: VoiceRef,
        style: Option<String>,
    ) -> Result<bool> {
        let engine = crate::narrators_io::valid_label(&self.path, engine, "engine id")?;
        self.update_narrator(name, |narrator| {
            if narrator.engine == engine && narrator.voice == voice && narrator.style == style {
                return false;
            }
            narrator.engine = engine;
            narrator.voice = voice;
            narrator.style = style;
            true
        })
    }

    /// Change speed, clamping to the supported range; `true` means lines should be staled.
    pub fn set_speed(&mut self, name: &str, speed: f32) -> Result<bool> {
        let speed = clamp_speed(speed);
        self.update_narrator(name, |narrator| {
            if narrator.speed == speed {
                return false;
            }
            narrator.speed = speed;
            true
        })
    }

    /// Change pitch, clamping to the supported range; `true` means lines should be staled.
    pub fn set_pitch(&mut self, name: &str, pitch: f32) -> Result<bool> {
        let pitch = clamp_pitch(pitch);
        self.update_narrator(name, |narrator| {
            if narrator.pitch_semitones == pitch {
                return false;
            }
            narrator.pitch_semitones = pitch;
            true
        })
    }

    pub fn set_color(&mut self, name: &str, color: [u8; 4]) -> Result<()> {
        self.update_narrator(name, |narrator| {
            if narrator.color == color {
                return false;
            }
            narrator.color = color;
            true
        })?;
        Ok(())
    }

    pub fn set_tags(&mut self, name: &str, accent: AccentTag, gender: GenderTag) -> Result<()> {
        self.update_narrator(name, |narrator| {
            if narrator.accent == accent && narrator.gender == gender {
                return false;
            }
            narrator.accent = accent;
            narrator.gender = gender;
            true
        })?;
        Ok(())
    }

    /// Persist the current collection to a staged file and atomically replace the store.
    pub fn save(&self) -> Result<()> {
        crate::narrators_io::write(&self.path, &self.narrators)
    }

    pub(super) fn add(&mut self, narrator: Narrator) -> Result<()> {
        if self
            .narrators
            .iter()
            .any(|item| item.name.eq_ignore_ascii_case(&narrator.name))
        {
            return Err(crate::narrators_io::import_error(
                &self.path,
                format!("a narrator named {:?} already exists", narrator.name),
            ));
        }
        let previous = self.narrators.clone();
        self.narrators.push(narrator);
        if let Err(error) = self.save() {
            self.narrators = previous;
            return Err(error);
        }
        Ok(())
    }

    fn update_narrator(
        &mut self,
        name: &str,
        update: impl FnOnce(&mut Narrator) -> bool,
    ) -> Result<bool> {
        let index = self
            .narrators
            .iter()
            .position(|narrator| narrator.name == name)
            .ok_or_else(|| {
                crate::narrators_io::import_error(
                    &self.path,
                    format!("narrator {name:?} was not found"),
                )
            })?;
        let previous = self.narrators[index].clone();
        if !update(&mut self.narrators[index]) {
            return Ok(false);
        }
        if let Err(error) = self.save() {
            self.narrators[index] = previous;
            return Err(error);
        }
        Ok(true)
    }

    fn validate_loaded(&self) -> Result<()> {
        for (index, narrator) in self.narrators.iter().enumerate() {
            crate::narrators_io::valid_label(&self.path, &narrator.name, "narrator name")?;
            crate::narrators_io::valid_label(&self.path, &narrator.engine, "engine id")?;
            if self.narrators[..index]
                .iter()
                .any(|previous| previous.name.eq_ignore_ascii_case(&narrator.name))
            {
                return Err(crate::narrators_io::import_error(
                    &self.path,
                    format!("duplicate narrator name {:?}", narrator.name),
                ));
            }
        }
        Ok(())
    }
}

impl NarratorSource for NarratorStore {
    fn snapshot(&self, name: &str) -> Option<NarratorSnapshot> {
        self.get(name).map(Narrator::snapshot)
    }

    fn default_narrator(&self) -> Option<String> {
        None
    }

    fn required_engine(&self, name: &str) -> Option<String> {
        NarratorStore::required_engine(self, name)
    }
}

impl NarratorSource for RwLock<NarratorStore> {
    fn snapshot(&self, name: &str) -> Option<NarratorSnapshot> {
        self.read().ok()?.snapshot(name)
    }

    fn default_narrator(&self) -> Option<String> {
        self.read().ok()?.default_narrator()
    }

    fn required_engine(&self, name: &str) -> Option<String> {
        self.read().ok()?.required_engine(name)
    }
}

fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.5, 2.0)
    } else {
        1.0
    }
}

fn clamp_pitch(pitch: f32) -> f32 {
    if pitch.is_finite() {
        pitch.clamp(-12.0, 12.0)
    } else {
        0.0
    }
}
