//! Model choice for Images, shared with the desktop picker.

use std::path::PathBuf;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_image::Catalog;

use crate::server::SlimServer;

const UNAVAILABLE: &str = "Image tools are unavailable: Images is switched off or could not start.";

#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct ChooseImageModel {
    /// An id from image_models.
    id: Option<String>,
    /// Full path to a local model folder to add and select.
    folder: Option<String>,
}

fn fail(message: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.to_string())])
}

#[tool_router(router = images_models_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "List the built-in and registered local Images models and show the current selection.",
        annotations(
            title = "List picture models",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_models(&self) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = runtime.images();
        let mut models = Vec::new();
        // This computer's picks, and any other size that is already here.
        let vram = slimllm_core::setup::gpu_total_mib();
        let picks: Vec<String> = [Catalog::regular(vram), Catalog::uncensored(vram)]
            .into_iter()
            .flatten()
            .map(|catalog| catalog.id)
            .collect();
        for catalog in Catalog::shipped().into_iter().flatten() {
            let ready = images.shipped_ready(&catalog.id);
            if ready || picks.contains(&catalog.id) {
                models.push(json!({
                    "id": catalog.id, "name": catalog.name, "local": false, "ready": ready,
                }));
            }
        }
        models.extend(images.local_models().into_iter().map(|model| {
            json!({"id": model.id, "name": model.name, "local": true, "ready": model.ready()})
        }));
        CallToolResult::structured(json!({"selected": images.selected_model(), "models": models}))
    }

    #[tool(
        description = "Select an Images model by id, or add and select a local model by folder. Give one of id or folder. The next picture uses this model. Ask the person before switching.",
        annotations(
            title = "Choose picture model",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn image_select_model(
        &self,
        Parameters(params): Parameters<ChooseImageModel>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = runtime.images();
        let id = match (params.id, params.folder) {
            (Some(id), None) => id,
            (None, Some(folder)) => {
                let folder = PathBuf::from(folder);
                if !folder.is_absolute() || !folder.is_dir() {
                    return fail("Give the full path to an existing model folder.");
                }
                match images.add_model(&folder) {
                    Ok(model) => model.id,
                    Err(error) => return fail(error),
                }
            }
            _ => return fail("Give one of id or folder."),
        };
        match images.select_model(id.clone()).await {
            Ok(()) => CallToolResult::structured(json!({"selected": id})),
            Err(error) => fail(error),
        }
    }
}
