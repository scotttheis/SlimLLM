//! Changes to the book's text and narrators, and what they make stale.

use super::*;

impl Session {
    /// Change a line's text; completed audio becomes stale only when the text changed.
    pub fn edit_line_text(&mut self, line_id: &str, text: impl Into<String>) -> Result<()> {
        let text = text.into();
        let line = self.find_line_mut(line_id)?;
        if line.text == text {
            return Ok(());
        }
        line.text = text;
        mark_stale(line);
        self.persist_manifest()
    }

    /// Apply ordered word-replacement rules to every line, persisting changes through the
    /// stale-aware line editor. Returns the IDs of lines whose text changed.
    pub fn apply_word_rules(&mut self, rules: &[WordRule]) -> Result<Vec<String>> {
        let source: Vec<_> = self
            .book
            .lines
            .iter()
            .map(|line| (line.id.clone(), line.text.clone()))
            .collect();
        let texts: Vec<_> = source.iter().map(|(_, text)| text.clone()).collect();
        let replacements = words::apply_rules(&texts, rules);
        let mut changed = Vec::new();
        for ((line_id, _), replacement) in source.into_iter().zip(replacements) {
            if let Some(text) = replacement {
                self.edit_line_text(&line_id, text)?;
                changed.push(line_id);
            }
        }
        Ok(changed)
    }

    /// Assign or clear a narrator; completed audio becomes stale when it changed.
    pub fn set_line_narrator(&mut self, line_id: &str, narrator: Option<String>) -> Result<()> {
        let line = self.find_line_mut(line_id)?;
        if line.narrator == narrator {
            return Ok(());
        }
        line.narrator = narrator;
        mark_stale(line);
        self.persist_manifest()
    }

    /// Clear narrators, restoring the narrator used for generated audio where recorded.
    pub fn clear_narrators(&mut self) -> Result<usize> {
        let changes: Vec<_> = self
            .book
            .lines
            .iter()
            .filter_map(|line| {
                let narrator = line.audio_narrator.clone();
                (line.narrator != narrator).then(|| (line.id.clone(), narrator))
            })
            .collect();
        for (line_id, narrator) in &changes {
            self.set_line_narrator(line_id, narrator.clone())?;
        }
        Ok(changes.len())
    }

    /// Clear generated line state and remove only those lines' WAVs from the session.
    pub fn clear_generated(&mut self) -> Result<usize> {
        let mut updated = self.book.clone();
        let mut audio_paths = Vec::new();
        let mut changed = 0;
        for line in &mut updated.lines {
            let has_audio_state = line.status != LineStatus::None
                || line.audio.is_some()
                || line.audio_narrator.is_some()
                || line.audio_engine.is_some()
                || line.duration.is_some()
                || line.failure.is_some();
            if !has_audio_state {
                continue;
            }
            audio_paths.push(self.audio_path(&line.id)?);
            line.status = LineStatus::None;
            line.audio = None;
            line.audio_narrator = None;
            line.audio_engine = None;
            line.duration = None;
            line.failure = None;
            changed += 1;
        }
        for path in audio_paths {
            match fs::symlink_metadata(&path) {
                Ok(metadata)
                    if metadata.file_type().is_file() || metadata.file_type().is_symlink() =>
                {
                    fs::remove_file(&path).map_err(|error| session_error(&path, error))?;
                }
                Ok(_) => return Err(session_error(&path, "generated audio is not a file")),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(session_error(&path, error)),
            }
        }
        if changed > 0 {
            self.replace_book(updated)?;
        }
        Ok(changed)
    }

    /// Mark every completed line stale so Generate All replaces its existing audio.
    pub fn mark_all_stale(&mut self) -> Result<usize> {
        let mut updated = self.book.clone();
        let mut changed = 0;
        for line in &mut updated.lines {
            if line.status == LineStatus::Done {
                line.status = LineStatus::Stale;
                changed += 1;
            }
        }
        if changed > 0 {
            self.replace_book(updated)?;
        }
        Ok(changed)
    }

    /// Mark completed lines stale when the settings of their assigned narrator change.
    pub fn mark_narrator_stale(&mut self, narrator: &str) -> Result<usize> {
        let mut changed = 0;
        for line in &mut self.book.lines {
            if line.narrator.as_deref() == Some(narrator) && line.status == LineStatus::Done {
                line.status = LineStatus::Stale;
                changed += 1;
            }
        }
        if changed > 0 {
            self.persist_manifest()?;
        }
        Ok(changed)
    }

    /// Keep assigned and recorded narrator names together after a store rename.
    pub fn rename_narrator(&mut self, old_name: &str, new_name: &str) -> Result<usize> {
        let mut updated = self.book.clone();
        let changed = crate::session_narrator::rename(&mut updated, old_name, new_name);
        if changed > 0 {
            self.replace_book(updated)?;
        }
        Ok(changed)
    }

    /// Clear narrator references after removal, returning lines to the no-narrator default.
    pub fn delete_narrator(&mut self, name: &str) -> Result<usize> {
        let mut updated = self.book.clone();
        let changed = crate::session_narrator::delete(&mut updated, name);
        if changed > 0 {
            self.replace_book(updated)?;
        }
        Ok(changed)
    }
}
