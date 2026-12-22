//! Types the shared operations hand to front ends (the image design notes `Shared operations`).

use std::path::PathBuf;

use crate::api::{Progress, Size};
use crate::plan::{Memory, Plan};
use crate::store_types::TurnStatus;

#[derive(Clone, Debug, PartialEq)]
pub struct SendRequest {
    /// None = start a new conversation.
    pub conversation: Option<String>,
    pub prompt: String,
    /// Pictures the person added to this message.
    pub attach: Vec<PathBuf>,
    /// Turn id to edit; None = latest result.
    pub base: Option<String>,
    /// None = decided by size.rs.
    pub size: Option<Size>,
    /// "Start from scratch": a plain new picture that ignores what the chat made before.
    pub fresh: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Started {
    pub conversation: String,
    pub turn: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Working,
    /// The picture model is being loaded ahead of time ([`crate::Images::load`]).
    Loading,
    Releasing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub state: State,
    pub current: Option<Started>,
    pub progress: Option<Progress>,
    pub last: Option<(Started, TurnStatus)>,
    /// Shown by doctor and MCP, never in the GUI.
    pub plan: Option<Plan>,
    /// The graphics and RAM reading `plan` was made from. Shown by MCP, never in the GUI.
    pub memory: Option<Memory>,
    pub holds_gpu: bool,
    /// The picture engine is running with the model in it.
    pub loaded: bool,
    /// The last finished picture could not be copied to the Output folder; the next good
    /// copy clears it.
    pub output_warning: Option<String>,
}

/// What [`crate::store::Store::copy_missing`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    pub copied: usize,
    pub failed: usize,
    pub first_error: Option<String>,
}

/// What [`crate::Images::clear_all`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleared {
    pub deleted: usize,
    pub kept_busy: usize,
    pub kept_uncopied: usize,
    /// The Output folder, for [`Cleared::message`].
    pub folder: PathBuf,
}

fn conversations(n: usize) -> String {
    format!("{n} conversation{}", if n == 1 { "" } else { "s" })
}

impl Cleared {
    /// What to tell the person.
    #[must_use]
    pub fn message(&self) -> String {
        let mut parts = Vec::new();
        if self.deleted > 0 {
            parts.push(format!("Deleted {}.", conversations(self.deleted)));
        }
        if self.kept_busy > 0 {
            parts.push(format!(
                "Kept {} where a picture is being made.",
                conversations(self.kept_busy)
            ));
        }
        if self.kept_uncopied > 0 {
            let whose = if self.kept_uncopied == 1 {
                "its"
            } else {
                "their"
            };
            parts.push(format!(
                "Kept {}: {whose} pictures could not be copied to {}.",
                conversations(self.kept_uncopied),
                self.folder.display()
            ));
        }
        if parts.is_empty() {
            return "Nothing to clear.".into();
        }
        parts.join(" ")
    }
}
