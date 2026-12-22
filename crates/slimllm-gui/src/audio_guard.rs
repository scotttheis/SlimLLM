//! Shared guards for book and narrator changes that can conflict with Audio work.

use crate::audio_state::AudioState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuardedOperation {
    DeleteLines,
    DeleteNarrator,
    ChangeLineNarrator,
    ChangeNarratorVoice,
    ClearGenerated,
    WordReplacer,
    OpenSavedBook,
    LoadOrUnload,
}

pub(crate) fn blocked_reason(
    state: &AudioState,
    operation: GuardedOperation,
) -> Option<&'static str> {
    let generation_active = state.generating || state.generation.worker_active();
    if generation_active {
        return Some("Stop generation first");
    }
    if state.busy {
        return Some("Wait for the current Audio operation");
    }
    if state.generation.exporting()
        && matches!(
            operation,
            GuardedOperation::ClearGenerated
                | GuardedOperation::WordReplacer
                | GuardedOperation::OpenSavedBook
        )
    {
        return Some("Wait for export to finish");
    }
    None
}

/// Why the open book may not be replaced now (import, paste, drop, Open Saved Book): the
/// worker writes into it and an export reads its working folder, which closing removes.
/// Checked when asked and again when the background import finishes.
pub(crate) fn replace_book_blocked(state: &AudioState) -> Option<&'static str> {
    if state.generating || state.generation.worker_active() {
        Some("Stop generation first")
    } else if state.generation.exporting() {
        Some("Wait for export to finish")
    } else {
        None
    }
}

impl AudioState {
    pub fn request_clear_lines(&mut self) {
        if let Some(reason) = blocked_reason(self, GuardedOperation::DeleteLines) {
            self.book.message = Some(reason.into());
            return;
        }
        self.book.request_clear_lines();
    }

    pub fn confirm_clear_lines(&mut self) {
        if let Some(reason) = blocked_reason(self, GuardedOperation::DeleteLines) {
            self.book.message = Some(reason.into());
            return;
        }
        self.book.confirm_clear_lines();
        self.words.changed_line_ids.clear();
    }

    pub fn clear_generated(&mut self) -> Result<usize, String> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::ClearGenerated) {
            self.book.message = Some(reason.into());
            return Err(reason.into());
        }
        self.book.clear_generated(false)
    }

    pub fn clear_line_narrators(&mut self) -> Result<usize, String> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::ChangeLineNarrator) {
            self.book.message = Some(reason.into());
            return Err(reason.into());
        }
        self.book.clear_narrators()
    }

    /// Gives a narrator to the selected lines, or to every line when none is selected.
    pub fn assign_narrator(&mut self, name: &str) -> Result<(), String> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::ChangeLineNarrator) {
            return Err(reason.into());
        }
        self.book.assign_narrator(name)
    }

    pub fn pick_line_narrator(
        &mut self,
        line_id: &str,
        narrator: Option<String>,
    ) -> Result<(), String> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::ChangeLineNarrator) {
            self.book.message = Some(reason.into());
            return Err(reason.into());
        }
        self.book.pick_narrator(line_id, narrator)
    }
}

#[cfg(test)]
#[path = "audio_guard_tests.rs"]
mod tests;
