//! Retry replaces and Undo removes: in both the old picture is deleted, because the person
//! asked for that by pressing the button. Blocking; callers use `spawn_blocking`.

use std::fs;
use std::path::Path;

use crate::error::{ImageError, Result};
use crate::store::Store;
use crate::store_types::{Conversation, Input, Turn, TurnStatus, turn_number};

impl Store {
    /// Adds `new` at the end.
    pub(crate) fn append_turn(&self, id: &str, new: &Turn) -> Result<()> {
        self.update(id, |c| {
            check_free(c, new)?;
            c.turns.push(new.clone());
            Ok(())
        })
    }

    /// Puts `new` where the turn `old` is and returns the removed turn (`None`: `old` is
    /// already gone, so `new` goes to the end). Turns made from `old` point at `new`.
    pub(crate) fn replace_turn(&self, id: &str, old: &str, new: &Turn) -> Result<Option<Turn>> {
        self.update(id, |c| {
            check_free(c, new)?;
            let Some(at) = c.turns.iter().position(|t| t.id == old) else {
                c.turns.push(new.clone());
                return Ok(None);
            };
            let removed = std::mem::replace(&mut c.turns[at], new.clone());
            for input in c.turns.iter_mut().flat_map(|t| t.inputs.iter_mut()) {
                if let Input::Turn { turn } = input
                    && turn == old
                {
                    turn.clone_from(&new.id);
                }
            }
            Ok(Some(removed))
        })
    }

    /// Takes the turn `old` out and returns it. Turns made from it point at what it was
    /// made from.
    pub(crate) fn remove_turn(&self, id: &str, old: &str) -> Result<Turn> {
        let points_at_old = |i: &Input| matches!(i, Input::Turn { turn } if turn == old);
        self.update(id, |c| {
            let Some(at) = c.turns.iter().position(|t| t.id == old) else {
                return Err(ImageError::Store(
                    "There is no such picture in this conversation.".into(),
                ));
            };
            if c.turns[at].status == TurnStatus::Running {
                return Err(ImageError::Store(
                    "That picture is still being made.".into(),
                ));
            }
            c.removed_up_to = c.removed_up_to.max(turn_number(old).unwrap_or(0));
            let removed = c.turns.remove(at);
            let base = removed
                .inputs
                .iter()
                .find(|i| matches!(i, Input::Turn { .. }));
            for turn in &mut c.turns {
                if let Some(at) = turn.inputs.iter().position(points_at_old) {
                    match base {
                        Some(base) => turn.inputs[at] = base.clone(),
                        None => {
                            turn.inputs.remove(at);
                        }
                    }
                }
            }
            Ok(removed)
        })
    }

    /// Deletes the files of a removed turn: its picture, the Output folder copy (only while it
    /// still is that picture) and, when `attached` is set, its copies of the attached pictures.
    /// A file that cannot be deleted is logged and left.
    pub(crate) fn discard(&self, id: &str, turn: &Turn, attached: bool) {
        if self.confirmed(turn)
            && let Some(copy) = &turn.copy
        {
            remove(Path::new(copy));
        }
        let picture = turn.result.iter().map(|r| r.file.as_str());
        let inputs = turn.inputs.iter().filter_map(|i| match i {
            Input::Attached { file, .. } if attached => Some(file.as_str()),
            _ => None,
        });
        for file in picture.chain(inputs) {
            match self.picture_path(id, file) {
                Ok(path) => remove(&path),
                Err(error) => tracing::warn!(%error, "left a replaced picture"),
            }
        }
    }
}

/// Another program may have added a turn since `new` was prepared.
fn check_free(c: &Conversation, new: &Turn) -> Result<()> {
    if c.turns.iter().any(|t| t.id == new.id) {
        return Err(ImageError::Store(
            "This conversation was changed by another SlimLLM window. Try again.".into(),
        ));
    }
    Ok(())
}

fn remove(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "could not delete {}", path.display());
    }
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
