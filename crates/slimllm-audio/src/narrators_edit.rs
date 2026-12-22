//! Store construction and single-write narrator edits used by the Audio manager.

use std::path::Path;

use crate::Result;
use crate::narrators::{Narrator, NarratorStore};
use crate::narrators_io::valid_label;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NarratorUpdate {
    pub renamed: bool,
    pub synthesis_changed: bool,
}

impl NarratorStore {
    /// Makes an empty store at the normal data path after a load error, so the UI can still
    /// report that error without substituting an unrelated file location.
    #[must_use]
    pub fn empty(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("audio").join("narrators.json"),
            narrators: Vec::new(),
        }
    }

    /// Replace a narrator's settings with one atomic store write.
    pub fn update(&mut self, old_name: &str, mut updated: Narrator) -> Result<NarratorUpdate> {
        updated.name = valid_label(&self.path, &updated.name, "narrator name")?;
        updated.engine = valid_label(&self.path, &updated.engine, "engine id")?;
        updated.speed = bounded(updated.speed, 0.5, 2.0, 1.0);
        updated.pitch_semitones = bounded(updated.pitch_semitones, -12.0, 12.0, 0.0);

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
        if self.narrators.iter().enumerate().any(|(other, narrator)| {
            other != index && narrator.name.eq_ignore_ascii_case(&updated.name)
        }) {
            return Err(crate::narrators_io::import_error(
                &self.path,
                format!("a narrator named {:?} already exists", updated.name),
            ));
        }

        let previous = self.narrators[index].clone();
        let changes = NarratorUpdate {
            renamed: previous.name != updated.name,
            synthesis_changed: previous.engine != updated.engine
                || previous.voice != updated.voice
                || previous.speed != updated.speed
                || previous.pitch_semitones != updated.pitch_semitones
                || previous.style != updated.style,
        };
        if previous == updated {
            return Ok(changes);
        }
        self.narrators[index] = updated;
        if let Err(error) = self.save() {
            self.narrators[index] = previous;
            return Err(error);
        }
        Ok(changes)
    }
}

fn bounded(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
#[path = "narrators_edit_tests.rs"]
mod tests;
