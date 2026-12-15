//! The desktop app's side panes over MCP (Rule 17): what the "Default" button at the bottom
//! of each right pane does (`slimllm_core::panes`).

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::panes::{self, PaneTab, ViewChange};

use crate::server::SlimServer;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PaneTabName {
    Chat,
    /// Voice is part of Chat's right pane, so this resets Chat's panes.
    Voice,
    Audio,
    Images,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ResetPaneWidthsParams {
    /// Which tab: "chat", "voice", "audio" or "images".
    pub tab: PaneTabName,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    System,
    Light,
    Dark,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ViewSettingsParams {
    /// "system", "light" or "dark". Leave out to keep it.
    pub theme: Option<ThemeName>,
    /// Show the panel on the left (chats, pictures, audio controls). Leave out to keep it.
    pub show_chats: Option<bool>,
    /// Show the panel on the right (model and settings). Leave out to keep it.
    pub show_side: Option<bool>,
}

#[tool_router(router = panes_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Read or change how the desktop app looks, like its View tab: light or dark, and whether the left and right side panels show. Call with no arguments to read. An open window applies a change the next time it redraws.",
        annotations(
            title = "View settings",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn view_settings(
        &self,
        Parameters(params): Parameters<ViewSettingsParams>,
    ) -> CallToolResult {
        let change = ViewChange {
            theme: params.theme.map(|theme| {
                match theme {
                    ThemeName::System => "system",
                    ThemeName::Light => "light",
                    ThemeName::Dark => "dark",
                }
                .to_owned()
            }),
            show_chats: params.show_chats,
            show_side: params.show_side,
        };
        let dir = self.ctx.paths.data_dir();
        let now = if change == ViewChange::default() {
            panes::view(dir)
        } else {
            panes::change_view(dir, &change)
        };
        match now {
            Ok(now) => {
                let shown = |flag| {
                    if flag == Some(false) {
                        "hidden"
                    } else {
                        "shown"
                    }
                };
                let mut result = CallToolResult::success(vec![ContentBlock::text(format!(
                    "Theme {}. Left panel {}. Right panel {}.",
                    now.theme.as_deref().unwrap_or("system"),
                    shown(now.show_chats),
                    shown(now.show_side)
                ))]);
                result.structured_content = Some(json!(now));
                result
            }
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!(
                "Could not change the view settings: {error}"
            ))]),
        }
    }

    #[tool(
        description = "Put the side panes of one desktop app tab back to their default widths, like the \"Default\" button at the bottom of its right pane. Give `tab`: \"chat\", \"voice\" (part of Chat's right pane, so the same as chat), \"audio\" or \"images\". Other tabs keep their widths. An open window applies it the next time it redraws.",
        annotations(
            title = "Default pane widths",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn reset_pane_widths(
        &self,
        Parameters(params): Parameters<ResetPaneWidthsParams>,
    ) -> CallToolResult {
        let (tab, name) = match params.tab {
            PaneTabName::Chat => (PaneTab::Chat, "chat"),
            PaneTabName::Voice => (PaneTab::Voice, "voice"),
            PaneTabName::Audio => (PaneTab::Audio, "audio"),
            PaneTabName::Images => (PaneTab::Images, "images"),
        };
        if let Err(error) = panes::reset_saved(self.ctx.paths.data_dir(), tab) {
            return CallToolResult::error(vec![ContentBlock::text(format!(
                "Could not reset the pane widths: {error}"
            ))]);
        }
        let mut result = CallToolResult::success(vec![ContentBlock::text(format!(
            "The {name} tab's panes are back to their default widths."
        ))]);
        result.structured_content = Some(json!({ "tab": name, "reset": true }));
        result
    }
}
