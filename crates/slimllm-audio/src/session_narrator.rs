//! Book-line updates caused by renaming or deleting a narrator.

use crate::book::{Book, LineStatus};

pub(crate) fn rename(book: &mut Book, old_name: &str, new_name: &str) -> usize {
    if old_name == new_name {
        return 0;
    }
    let mut changed = 0;
    for line in &mut book.lines {
        let mut line_changed = false;
        if line.narrator.as_deref() == Some(old_name) {
            line.narrator = Some(new_name.to_owned());
            line_changed = true;
        }
        if line.audio_narrator.as_deref() == Some(old_name) {
            line.audio_narrator = Some(new_name.to_owned());
            line_changed = true;
        }
        changed += usize::from(line_changed);
    }
    changed
}

pub(crate) fn delete(book: &mut Book, name: &str) -> usize {
    let mut changed = 0;
    for line in &mut book.lines {
        let assigned = line.narrator.as_deref() == Some(name);
        let recorded = line.audio_narrator.as_deref() == Some(name);
        if assigned {
            line.narrator = None;
            line.audio_narrator = None;
        } else if recorded {
            line.audio_narrator = None;
        }
        if assigned || recorded {
            if line.status == LineStatus::Done {
                line.status = LineStatus::Stale;
            }
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
#[path = "session_narrator_tests.rs"]
mod tests;
