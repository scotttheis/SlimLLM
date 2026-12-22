//! Favorite models over MCP (Rule 17; user request 2026-12-07): the hearts in the desktop
//! app's Chat and Audio model pickers. A favorite is listed first by `list_models` /
//! `audio_list_models` and in the app (`slimllm_core::favorites`).

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::favorites::{FavoriteKind, Favorites};

use crate::server::SlimServer;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FavoriteList {
    /// The Chat model picker (ids from list_models).
    Chat,
    /// The Audio speech model picker (ids from audio_list_models).
    Audio,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FavoriteModelParams {
    /// Which picker: "chat" or "audio".
    pub list: FavoriteList,
    /// The model id, from list_models or audio_list_models.
    pub id: String,
    /// true (default) to make it a favorite and move it to the top; false to remove it.
    pub favorite: Option<bool>,
}

#[tool_router(router = favorites_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Favorite a model, like the heart in the desktop app's model picker: a favorite moves to the top of the Chat list (list_models) or the Audio list (audio_list_models), newest favorite first. Give `list` (\"chat\" or \"audio\"), `id`, and `favorite` (default true; false removes it). Returns the list's favorites in order.",
        annotations(
            title = "Favorite a model",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn favorite_model(
        &self,
        Parameters(params): Parameters<FavoriteModelParams>,
    ) -> CallToolResult {
        let id = params.id.trim();
        if id.is_empty() {
            return CallToolResult::error(vec![ContentBlock::text(
                "Give the model id from list_models or audio_list_models.",
            )]);
        }
        let kind = match params.list {
            FavoriteList::Chat => FavoriteKind::Chat,
            FavoriteList::Audio => FavoriteKind::Audio,
        };
        let favorite = params.favorite.unwrap_or(true);
        let data = self.ctx.paths.data_dir();
        let mut favorites = Favorites::load(data);
        favorites.set(kind, id, favorite);
        if let Err(error) = favorites.save(data) {
            return CallToolResult::error(vec![ContentBlock::text(format!(
                "Could not save the favorites: {error}"
            ))]);
        }
        let message = if favorite {
            format!("'{id}' is a favorite: it is listed first.")
        } else {
            format!("'{id}' is no longer a favorite.")
        };
        let mut result = CallToolResult::success(vec![ContentBlock::text(message)]);
        result.structured_content = Some(json!({
            "id": id,
            "favorite": favorite,
            "favorites": favorites.list(kind),
        }));
        result
    }
}
