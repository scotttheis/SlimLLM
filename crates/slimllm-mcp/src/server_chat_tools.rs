//! The desktop chat's `.MD` and Assistant buttons over MCP (Rule 17): the chosen agents
//! file, the Assistant's name, and switching either button (`slimllm_core::chat_tools`).

use std::path::PathBuf;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::chat_tools::{self, ChatTools, Switch};
use slimllm_core::secret::SecretFiles;

use crate::server::SlimServer;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetChatToolsParams {
    /// Full path of the file `.MD` reads (.md or .txt). Leave out to keep it.
    pub agents_file: Option<String>,
    /// true forgets the chosen file.
    pub forget_agents_file: Option<bool>,
    /// New name of the Assistant (its tab and button); empty text restores "Assistant".
    pub assistant_name: Option<String>,
    /// Switch `.MD` on or off in the open desktop window.
    pub md: Option<bool>,
    /// Switch the Assistant button (full access to this computer, only for messages sent
    /// from the Assistant tab) on or off in the open desktop window. On also opens that tab.
    pub assistant: Option<bool>,
    /// Start (true) or end (false) an anonymous chat in the open desktop window: it is never
    /// saved, and ending it erases it. Ignored while an answer is being written.
    pub anonymous: Option<bool>,
}

fn report(tools: &ChatTools, note: &str) -> CallToolResult {
    let file = tools.agents_file.as_ref().map(|f| f.display().to_string());
    let mut result = CallToolResult::success(vec![ContentBlock::text(format!(
        "Agents file: {}. The full-access button is called {}.{note}",
        file.as_deref().unwrap_or("none chosen"),
        tools.assistant_label()
    ))]);
    result.structured_content = Some(json!({
        "agents_file": file,
        "assistant_name": tools.assistant_label(),
    }));
    result
}

fn failed(text: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text.into())])
}

#[tool_router(router = chat_tools_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Read which agents file the desktop chat's .MD button uses and what the full-access Assistant button is called.",
        annotations(
            title = "Chat tools",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn chat_tools(&self) -> CallToolResult {
        report(&ChatTools::load(self.ctx.paths.data_dir()), "")
    }

    #[tool(
        description = "Change the desktop chat's .MD and Assistant buttons: choose or forget the agents file, rename the Assistant button, switch either button on or off in the open window, or start or end an anonymous chat there. Assistant opens the Assistant tab and gives the local model FULL ACCESS to this computer (files and commands, without asking) for messages sent from that tab: get the user's approval first. Buttons are never saved as on; with no window open, switching does nothing.",
        annotations(
            title = "Set chat tools",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_chat_tools(
        &self,
        Parameters(params): Parameters<SetChatToolsParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        // It can give full access (Rule 16): never from the network.
        if crate::http::over_http(&context.extensions) {
            return failed(
                "set_chat_tools is not available over HTTP: it can give the chat full access, \
                 so only the person at this computer may use it (stdio MCP or the app).",
            );
        }
        let dir = self.ctx.paths.data_dir();
        let mut tools = ChatTools::load(dir);
        if let Some(file) = &params.agents_file {
            let path = PathBuf::from(file);
            if !path.is_absolute() {
                return failed("agents_file must be a full path, for example C:/me/AGENTS.md.");
            }
            let secrets = SecretFiles::new(dir, self.ctx.config_path.as_deref());
            if let Err(error) = secrets
                .refuse(&path)
                .and_then(|()| chat_tools::read_agents(&path).map(drop))
            {
                return failed(error);
            }
            tools.agents_file = Some(path);
        } else if params.forget_agents_file == Some(true) {
            tools.agents_file = None;
        }
        if let Some(name) = &params.assistant_name {
            tools.rename_assistant(name);
        }
        if params.md == Some(true) && tools.agents_file.is_none() {
            return failed("No agents file is chosen: give agents_file as well.");
        }
        let switch = Switch {
            md: params.md,
            assistant: params.assistant,
            anonymous: params.anonymous,
        };
        // Sent even when empty: it makes an open window read the changes.
        if let Err(error) = tools
            .save(dir)
            .and_then(|()| chat_tools::request_switch(dir, switch))
        {
            return failed(format!("Could not save the change: {error}"));
        }
        let note = if params
            .md
            .or(params.assistant)
            .or(params.anonymous)
            .is_some()
        {
            " An open window switches its buttons on its next redraw."
        } else {
            ""
        };
        report(&tools, note)
    }
}
