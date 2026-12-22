//! The Images tool for the Output folder, where finished pictures are copied.

use std::path::PathBuf;
use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use serde_json::json;
use slimllm_image::Images;
use slimllm_image::store_types::TurnStatus;

use super::params::{ImageOutputAction, ImageOutputParams};
use super::util::error_text;
use crate::server::SlimServer;

const UNAVAILABLE: &str = "Image tools are unavailable: Images is switched off or could not start.";
/// What every tool that needs the Output folder answers before one is picked.
pub(crate) const NO_OUTPUT: &str = "Pick an Output folder first (image_output set).";

fn fail(text: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text.to_string())])
}

/// Finished pictures without a confirmed copy. Hashes the copies, so it is blocking.
fn missing(images: &Images) -> usize {
    let store = images.store();
    store
        .list()
        .iter()
        .filter_map(|s| store.open(&s.id, &|_| true, true).ok())
        .flat_map(|c| c.turns)
        .filter(|t| t.status == TurnStatus::Done && t.result.is_some() && !store.confirmed(t))
        .count()
}

/// The blocking work of `image_output`.
fn output(images: &Images, params: ImageOutputParams) -> CallToolResult {
    let store = images.store();
    let path_text = |folder: Option<PathBuf>| folder.map(|f| f.to_string_lossy().into_owned());
    match params.action {
        ImageOutputAction::Get => CallToolResult::structured(json!({
            "folder": path_text(store.output().folder),
            "missing": missing(images),
        })),
        ImageOutputAction::Set => {
            let Some(folder) = params.folder else {
                return fail("Give the folder to use as the Output folder.");
            };
            if let Err(error) = store.set_output(&PathBuf::from(folder)) {
                return fail(error_text(error));
            }
            copied(images)
        }
        ImageOutputAction::Copy => {
            if store.output().folder.is_none() {
                return fail(NO_OUTPUT);
            }
            copied(images)
        }
    }
}

/// Copies what has no copy yet and says how it went.
fn copied(images: &Images) -> CallToolResult {
    let done = images.store().copy_missing();
    let folder = images.store().output().folder;
    CallToolResult::structured(json!({
        "folder": folder.map(|f| f.to_string_lossy().into_owned()),
        "copied": done.copied,
        "failed": done.failed,
    }))
}

#[tool_router(router = images_output_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "The Output folder: every finished picture is copied there, and image_manage delete and clear_all need it. action `get` returns `folder` (null before one is picked) and `missing`, the number of finished pictures with no good copy. action `set` with `folder` (a full path; created if missing) picks it and copies the missing pictures; ask the person before `set`. action `copy` copies the missing ones. `set` and `copy` return `folder`, `copied` and `failed`. Copies never overwrite a file.",
        annotations(
            title = "Output folder for pictures",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_output(
        &self,
        Parameters(params): Parameters<ImageOutputParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = Arc::clone(runtime.images());
        match tokio::task::spawn_blocking(move || output(&images, params)).await {
            Ok(result) => result,
            Err(error) => fail(format!(
                "The work on the Output folder did not finish: {error}"
            )),
        }
    }
}
