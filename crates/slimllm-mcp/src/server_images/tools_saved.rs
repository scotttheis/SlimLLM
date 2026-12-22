//! Images tools for saved pictures: list, get, export, manage, folder.

use std::path::{Path, PathBuf};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use serde_json::{Value, json};
use slimllm_image::ImageError;
use slimllm_image::folder::show_folder;
use slimllm_image::picture::{downscale_png, to_base64};
use slimllm_image::store_types::{Conversation, Input, Turn, TurnStatus};

use super::params::{
    ImageExportParams, ImageFolderParams, ImageGetParams, ImageListParams, ImageManageAction,
    ImageManageParams,
};
use super::tools_output::NO_OUTPUT;
use super::util::{error_text, turn_status_name};
use crate::server::SlimServer;

const UNAVAILABLE: &str = "Image tools are unavailable: Images is switched off or could not start.";
const DEFAULT_LIMIT: usize = 50;
const PICTURE_SIDE: u32 = 1024;

fn fail(text: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text.to_string())])
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn turn_json(images: &slimllm_image::Images, id: &str, turn: &Turn) -> Result<Value, String> {
    let store = images.store();
    let file = |name: &str| {
        store
            .picture_path(id, name)
            .map(|p| path_text(&p))
            .map_err(error_text)
    };
    let result = turn.result.as_ref().map(|r| file(&r.file)).transpose()?;
    let mut attachments = Vec::new();
    for input in &turn.inputs {
        if let Input::Attached { file: name, .. } = input {
            attachments.push(file(name)?);
        }
    }
    Ok(json!({
        "turn": turn.id,
        "prompt": turn.prompt,
        "memory": turn.memory,
        "sent": turn.sent,
        "status": turn_status_name(turn.status),
        "error": turn.error,
        "seed": turn.made_with.as_ref().map(|m| m.seed),
        "width": turn.size.width,
        "height": turn.size.height,
        "result": result,
        "attachments": attachments,
    }))
}

fn conversation_json(
    images: &slimllm_image::Images,
    conversation: &Conversation,
) -> Result<Value, String> {
    let turns = conversation
        .turns
        .iter()
        .map(|t| turn_json(images, &conversation.id, t))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "conversation": conversation.id,
        "title": conversation.title,
        "created": conversation.created,
        "updated": conversation.updated,
        "turns": turns,
    }))
}

fn picture_block(
    images: &slimllm_image::Images,
    id: &str,
    turn: &Turn,
) -> Result<ContentBlock, String> {
    let Some(result) = turn
        .result
        .as_ref()
        .filter(|_| turn.status == TurnStatus::Done)
    else {
        return Err("There is no finished picture to show.".into());
    };
    let path = images
        .store()
        .picture_path(id, &result.file)
        .map_err(error_text)?;
    let png = std::fs::read(&path).map_err(|e| format!("Could not read the picture: {e}"))?;
    let small = downscale_png(&png, PICTURE_SIDE).map_err(error_text)?;
    Ok(ContentBlock::image(to_base64(&small), "image/png"))
}

/// The blocking work of `image_manage`: deleting copies pictures first.
fn manage(images: &slimllm_image::Images, params: ImageManageParams) -> CallToolResult {
    let refused = |error| match error {
        ImageError::NoOutput => fail(NO_OUTPUT),
        other => fail(error_text(other)),
    };
    let ok = || CallToolResult::structured(json!({ "ok": true }));
    match params.action {
        ImageManageAction::Rename => {
            let Some(id) = params.conversation else {
                return fail("Give the conversation to rename.");
            };
            let Some(title) = params.title else {
                return fail("Give a title to rename the conversation.");
            };
            images
                .store()
                .rename(&id, &title)
                .map_or_else(refused, |()| ok())
        }
        ImageManageAction::Delete => {
            let Some(id) = params.conversation else {
                return fail("Give the conversation to delete.");
            };
            if params.confirm != Some(true) {
                return fail("Say confirm: true to delete this conversation.");
            }
            images.delete_kept(&id).map_or_else(refused, |()| ok())
        }
        ImageManageAction::Undo => {
            let (Some(id), Some(turn)) = (params.conversation, params.turn) else {
                return fail("Give the conversation and the turn to undo.");
            };
            if params.confirm != Some(true) {
                return fail("Say confirm: true to delete this picture.");
            }
            images.undo(&id, &turn).map_or_else(refused, |_| ok())
        }
        ImageManageAction::ClearAll => {
            if params.conversation.is_some() {
                return fail("clear_all deletes every conversation: leave `conversation` out.");
            }
            if params.confirm != Some(true) {
                return fail("Say confirm: true to delete every conversation.");
            }
            images.clear_all().map_or_else(refused, |cleared| {
                CallToolResult::structured(json!({
                    "deleted": cleared.deleted,
                    "kept_busy": cleared.kept_busy,
                    "kept_uncopied": cleared.kept_uncopied,
                    "message": cleared.message(),
                }))
            })
        }
    }
}

#[tool_router(router = images_saved_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "List saved picture conversations, newest first: ID, title, last change, number of pictures, and the file path of the newest picture. `limit` defaults to 50.",
        annotations(
            title = "List pictures",
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_list(&self, Parameters(params): Parameters<ImageListParams>) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let limit = params.limit.unwrap_or(DEFAULT_LIMIT);
        let list: Vec<Value> = runtime
            .images()
            .store()
            .list()
            .into_iter()
            .take(limit)
            .map(|s| {
                json!({
                    "conversation": s.id,
                    "title": s.title,
                    "updated": s.updated,
                    "pictures": s.pictures,
                    "newest_picture": s.newest_picture.as_deref().map(path_text),
                })
            })
            .collect();
        CallToolResult::structured(json!({ "conversations": list }))
    }

    #[tool(
        description = "Show a saved picture conversation, or one turn of it: prompt, status, seed, size, and the full file paths of the result and attached pictures. `include_picture: true` also returns the result picture itself (shrunk to at most 1024 pixels on the longest side); ask the person before reading a picture file.",
        annotations(
            title = "Show picture",
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_get(&self, Parameters(params): Parameters<ImageGetParams>) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = runtime.images();
        let conversation = match images.open(&params.conversation) {
            Ok(c) => c,
            Err(error) => return fail(error_text(error)),
        };
        let include = params.include_picture.unwrap_or(false);
        let (value, turn) = match &params.turn {
            Some(id) => {
                let Some(turn) = conversation.turns.iter().find(|t| &t.id == id) else {
                    return fail("There is no such turn in this conversation.");
                };
                match turn_json(images, &conversation.id, turn) {
                    Ok(mut v) => {
                        v["conversation"] = json!(conversation.id);
                        (v, Some(turn))
                    }
                    Err(error) => return fail(error),
                }
            }
            None => match conversation_json(images, &conversation) {
                Ok(v) => (v, conversation.latest_result()),
                Err(error) => return fail(error),
            },
        };
        let mut out = CallToolResult::structured(value);
        if include {
            let block = turn
                .ok_or_else(|| "There is no finished picture to show.".to_string())
                .and_then(|t| picture_block(images, &conversation.id, t));
            match block {
                Ok(block) => out.content.push(block),
                Err(error) => return fail(error),
            }
        }
        out
    }

    #[tool(
        description = "Save a copy of a finished picture to a file (.png, .jpg or .webp). `turn` defaults to the latest finished one; an existing file is only replaced with `overwrite: true`. Ask the person before writing the file. Returns the path and the size in bytes.",
        annotations(
            title = "Export picture",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_export(
        &self,
        Parameters(params): Parameters<ImageExportParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let target = PathBuf::from(&params.path);
        if !target.is_absolute() {
            return fail("Give the full path of the file to write.");
        }
        let secrets = slimllm_core::secret::SecretFiles::new(
            self.ctx.paths.data_dir(),
            self.ctx.config_path.as_deref(),
        );
        if let Err(error) = secrets.refuse(&target) {
            return fail(error);
        }
        let images = std::sync::Arc::clone(runtime.images());
        let overwrite = params.overwrite.unwrap_or(false);
        let job = tokio::task::spawn_blocking({
            let target = target.clone();
            move || {
                images.store().export(
                    &params.conversation,
                    params.turn.as_deref(),
                    &target,
                    overwrite,
                )
            }
        });
        match job.await {
            Ok(Ok(bytes)) => CallToolResult::structured(json!({
                "path": path_text(&target),
                "bytes": bytes,
            })),
            Ok(Err(error)) => fail(error_text(error)),
            Err(error) => fail(format!("The export did not finish: {error}")),
        }
    }

    #[tool(
        description = "Rename or delete saved picture conversations. action `rename` needs `conversation` and `title`. action `delete` needs `conversation` and `confirm: true`; action `clear_all` needs `confirm: true` and deletes every conversation. A deleted conversation is gone for good, but its pictures stay in the Output folder (see image_output; without one both are refused). A conversation whose pictures cannot be copied there, or with a picture being made, is kept. action `undo` needs `conversation`, `turn` and `confirm: true`: it takes that one turn out and deletes its picture, the Output folder copy too. Ask the person before deleting.",
        annotations(
            title = "Rename or delete pictures",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_manage(
        &self,
        Parameters(params): Parameters<ImageManageParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = std::sync::Arc::clone(runtime.images());
        match tokio::task::spawn_blocking(move || manage(&images, params)).await {
            Ok(result) => result,
            Err(error) => fail(format!(
                "The work on the conversations did not finish: {error}"
            )),
        }
    }

    #[tool(
        description = "Where the created pictures are stored: returns the folder's full path (the folder is created if missing). `open: true` also shows it in the file manager on this computer; ask the person before opening it. Returns `path` and `opened`.",
        annotations(
            title = "Pictures folder",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_folder(
        &self,
        Parameters(params): Parameters<ImageFolderParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let folder = match runtime.images().store().pictures_folder() {
            Ok(folder) => folder,
            Err(error) => return fail(error_text(error)),
        };
        let open = params.open.unwrap_or(false);
        if open && let Err(error) = show_folder(&folder) {
            return fail(format!("Could not open the folder: {}", error_text(error)));
        }
        CallToolResult::structured(json!({ "path": path_text(&folder), "opened": open }))
    }
}
