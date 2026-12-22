//! The saved-conversation data model and id rules (the image design notes `## Store`). Pure: no disk.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::api::Size;
use crate::error::{ImageError, Result};
use crate::plan::Strategy;

pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub format_version: u32,
    pub revision: u64,
    pub id: String,
    pub title: String,
    pub created: String,
    pub updated: String,
    pub turns: Vec<Turn>,
    /// Highest turn number that was removed by Undo; it is not used again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub removed_up_to: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    Create,
    Edit,
    /// An edit of a finished picture with the slower, better model.
    Improve,
    /// A finished picture made larger.
    Upscale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Running,
    Done,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Input {
    Turn { turn: String },
    Attached { file: String, name: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnResult {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MadeWith {
    pub engine: String,
    pub bundle: String,
    pub seed: u32,
    pub steps: u32,
    pub strategy: Strategy,
    pub budget_mib: u32,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    pub kind: TurnKind,
    pub prompt: String,
    pub created: String,
    pub inputs: Vec<Input>,
    pub size: Size,
    pub status: TurnStatus,
    pub error: Option<String>,
    pub result: Option<TurnResult>,
    pub made_with: Option<MadeWith>,
    /// Earlier prompts sent along as context, oldest first; empty for a plain message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<String>,
    /// The whole text the engine got, when it is more than `prompt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// Where the finished picture was copied to in the Output folder (full path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
}

// `seconds` is never NaN, so full equality is safe.
impl Eq for Turn {}
impl Eq for MadeWith {}

/// A new id like `20261210-184500-a1b2c3` (same shape as saved chats).
#[must_use]
pub fn new_conversation_id() -> String {
    let now = OffsetDateTime::now_utc();
    let random: [u8; 3] = rand::random();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        hex::encode(random)
    )
}

/// `t0001`, `t0002`, ...: one more than the highest id in use, so ids are never reused.
#[must_use]
pub fn next_turn_id(conversation: &Conversation) -> String {
    let max = conversation
        .turns
        .iter()
        .filter_map(|t| turn_number(&t.id))
        .max()
        .unwrap_or(0)
        .max(conversation.removed_up_to);
    format!("t{:04}", max + 1)
}

pub(crate) fn turn_number(id: &str) -> Option<u32> {
    id.strip_prefix('t')?.parse().ok()
}

/// First 60 characters of the prompt, on one line.
#[must_use]
pub fn title_from(prompt: &str) -> String {
    let one_line = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Refuses a conversation written by a newer SlimLLM.
pub fn check_version(conversation: &Conversation) -> Result<()> {
    if conversation.format_version > FORMAT_VERSION {
        return Err(ImageError::Store("made by a newer SlimLLM".into()));
    }
    Ok(())
}

impl Conversation {
    /// Every seed any turn was made with.
    #[must_use]
    pub fn used_seeds(&self) -> Vec<u32> {
        self.turns
            .iter()
            .filter_map(|t| t.made_with.as_ref().map(|m| m.seed))
            .collect()
    }

    /// `turn`, or for an upscaled picture the one it was made from: editing and improving
    /// work on that, not on the huge copy.
    #[must_use]
    pub fn source_of<'a>(&'a self, turn: &'a Turn) -> &'a Turn {
        if turn.kind != TurnKind::Upscale {
            return turn;
        }
        let from = turn.inputs.iter().find_map(|input| match input {
            Input::Turn { turn } => self.turns.iter().find(|t| &t.id == turn),
            Input::Attached { .. } => None,
        });
        from.unwrap_or(turn)
    }

    /// The last turn that finished with a picture.
    #[must_use]
    pub fn latest_result(&self) -> Option<&Turn> {
        self.turns
            .iter()
            .rev()
            .find(|t| t.status == TurnStatus::Done && t.result.is_some())
    }
}
