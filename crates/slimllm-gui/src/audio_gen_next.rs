//! Which Generate button is the next step (it gets the blue outline).

use std::collections::HashSet;

use slimllm_audio::book::LineStatus;

use crate::audio_state::AudioState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerateStep {
    All,
    Selected,
}

impl AudioState {
    /// Generate Selected Line while some lines are selected, otherwise Generate All; `None`
    /// until pressing it would work: a loaded model, and a narrator chosen for every line it
    /// covers.
    pub fn next_generate(&self) -> Option<GenerateStep> {
        let ready = self.loaded_model.is_some() && self.book.session.is_some() && !self.busy;
        let flags = self
            .generation
            .buttons(true, ready, self.generation.exporting());
        if !flags.generate_all || self.generating {
            return None;
        }
        let selected = self.book.selection.len();
        let some = selected > 0 && selected < self.book.rows.len();
        let mut rows = self
            .book
            .rows
            .iter()
            .filter(|row| !some || self.book.selection.contains(&row.line_id))
            .filter(|row| !row.text.trim().is_empty());
        let speakable = self.speakable_narrators();
        let mut work_left = false;
        let chosen = rows.all(|row| {
            work_left |= row.status != LineStatus::Done;
            row.narrator
                .as_deref()
                .is_some_and(|name| speakable.contains(name))
        });
        (chosen && work_left).then_some(if some {
            GenerateStep::Selected
        } else {
            GenerateStep::All
        })
    }

    /// The narrators the loaded speech model can use.
    pub(crate) fn speakable_narrators(&self) -> HashSet<&str> {
        let engine = self.narrators.loaded_engine.as_deref();
        self.narrators
            .narrators
            .iter()
            .filter(|narrator| Some(narrator.engine.as_str()) == engine)
            .map(|narrator| narrator.name.as_str())
            .collect()
    }
}
