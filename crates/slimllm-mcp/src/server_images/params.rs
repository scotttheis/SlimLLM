//! Images MCP tool parameters. Every field has a doc comment: it becomes the parameter's
//! description, which `tests/contract.rs` requires.

use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageCreateParams {
    /// What the picture should show.
    pub prompt: String,
    /// Continue this chat (ID from image_create or image_list): the new prompt changes its
    /// latest picture. Omit to start a new chat.
    pub conversation: Option<String>,
    /// With `conversation`: make a plain new picture that ignores the chat so far.
    pub fresh: Option<bool>,
    /// Width in pixels. Give both width and height, or neither.
    pub width: Option<u32>,
    /// Height in pixels. Give both width and height, or neither.
    pub height: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageEditParams {
    /// What to change, or what to add.
    pub prompt: String,
    /// Conversation ID from image_create or image_list; omit to start from `pictures` only.
    pub conversation: Option<String>,
    /// Turn to edit; omit for the latest result of the conversation.
    pub turn: Option<String>,
    /// Paths of up to 3 picture files to add to this message.
    pub pictures: Option<Vec<String>>,
    /// Width in pixels. Give both width and height, or neither.
    pub width: Option<u32>,
    /// Height in pixels. Give both width and height, or neither.
    pub height: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageImproveParams {
    /// Conversation ID from image_create or image_list.
    pub conversation: String,
    /// Turn whose picture to improve; the latest finished one when left out.
    pub turn: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageUpscaleParams {
    /// Conversation ID from image_create or image_list.
    pub conversation: String,
    /// Turn whose picture to upscale; the latest finished one when left out.
    pub turn: Option<String>,
    /// How many times as wide and tall: 2, 4, 6 or 8.
    pub factor: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageRetryParams {
    /// Conversation ID from image_create or image_list.
    pub conversation: String,
    /// Turn to make again.
    pub turn: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageStatusParams {
    /// Seconds to wait for a change before answering (at most 600).
    pub wait_seconds: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageListParams {
    /// How many conversations to list, newest first (default 50).
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageGetParams {
    /// Conversation ID from image_list.
    pub conversation: String,
    /// One turn of the conversation; omit for the whole conversation.
    pub turn: Option<String>,
    /// Also return the picture itself (default false).
    pub include_picture: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageExportParams {
    /// Conversation ID from image_list.
    pub conversation: String,
    /// Turn to export; omit for the latest.
    pub turn: Option<String>,
    /// Where to write the picture file.
    pub path: String,
    /// Replace the file when it already exists (default false).
    pub overwrite: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageManageAction {
    /// Give the conversation a new title.
    Rename,
    /// Delete the conversation; its pictures stay in the Output folder.
    Delete,
    /// Delete every conversation (no `conversation` needed).
    ClearAll,
    /// Take one turn out of a conversation and delete its picture.
    Undo,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageManageParams {
    /// Conversation ID from image_list (for rename, delete and undo).
    pub conversation: Option<String>,
    /// What to do with the conversation.
    pub action: ImageManageAction,
    /// The new title (for rename).
    pub title: Option<String>,
    /// Turn ID from image_get (for undo).
    pub turn: Option<String>,
    /// Must be true to delete, clear_all or undo.
    pub confirm: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImagePromptParams {
    /// What the person wants to see, in their own words.
    pub request: String,
    /// Chat model id from list_models. Default: the configured or loaded model.
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ImageOutputAction {
    /// Say which folder is used and how many pictures are not in it.
    Get,
    /// Use another folder.
    Set,
    /// Copy the pictures that have no copy yet.
    Copy,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageOutputParams {
    /// `get` the folder, `set` it, or `copy` the pictures that have no copy yet.
    pub action: ImageOutputAction,
    /// Full path of the Output folder (for set).
    pub folder: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageFolderParams {
    /// Also show the folder in the file manager (default false).
    pub open: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageReleaseParams {
    /// Release the graphics card even when another program's work holds it (default false).
    pub force: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_fields_are_refused_and_actions_are_lowercase() {
        let bad = serde_json::from_str::<ImageCreateParams>(r#"{"prompt":"a","extra":1}"#);
        assert!(bad.is_err());
        let ok: ImageManageParams =
            serde_json::from_str(r#"{"conversation":"c","action":"delete","confirm":true}"#)
                .expect("parses");
        assert_eq!(ok.action, ImageManageAction::Delete);
    }
}
