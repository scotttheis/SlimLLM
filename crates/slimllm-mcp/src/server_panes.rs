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
    /// Which tab the window shows. Leave out to keep it.
    pub tab: Option<TabName>,
    /// The Internet switch under Chat's box. Leave out to keep it.
    pub internet: Option<bool>,
    /// Whether Audio asks before unloading the chat model ("Don't ask again" sets false).
    pub ask_before_unloading: Option<bool>,
    /// "Expand all" or "Collapse all" tool calls; needs an open window.
    pub tool_calls: Option<ToolCalls>,
    /// Id of a saved chat to show in the open window.
    pub open_chat: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TabName {
    Chat,
    Audio,
    Images,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToolCalls {
    Expand,
    Collapse,
}

#[tool_router(router = panes_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Read or change what the desktop app shows: the tab (Chat, Audio, Images), light or dark, the side panels, the Internet switch, asking before the chat model is unloaded, tool calls expanded or collapsed, and which saved chat is open. Call with no arguments to read, including whether a window is open. An open window applies a change at once.",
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
            tab: params.tab.map(|tab| {
                match tab {
                    TabName::Chat => "chat",
                    TabName::Audio => "audio",
                    TabName::Images => "images",
                }
                .to_owned()
            }),
            internet: params.internet,
            ask_before_unloading: params.ask_before_unloading,
            tool_calls_open: params.tool_calls.map(|c| matches!(c, ToolCalls::Expand)),
            open_chat: params.open_chat,
        };
        let dir = self.ctx.paths.data_dir();
        let open = slimllm_core::window::read_state(dir);
        if open.is_none() && (change.tool_calls_open.is_some() || change.open_chat.is_some()) {
            return CallToolResult::error(vec![ContentBlock::text(
                "Nothing was changed: tool_calls and open_chat need an open SlimLLM window.",
            )]);
        }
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
                    "Window {}. Tab {}. Theme {}. Left panel {}. Right panel {}.",
                    if open.is_some() { "open" } else { "closed" },
                    now.tab.as_deref().unwrap_or("chat"),
                    now.theme.as_deref().unwrap_or("system"),
                    shown(now.show_chats),
                    shown(now.show_side)
                ))]);
                let mut data = json!(now);
                data["window_open"] = json!(open.is_some());
                data["answering"] = json!(open.is_some_and(|w| w.answering));
                result.structured_content = Some(data);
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
