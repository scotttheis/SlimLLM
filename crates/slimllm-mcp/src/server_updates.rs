//! Updating SlimLLM over MCP (Rule 17): what the "newer version" card in the desktop app does
//! (`slimllm_core::updates`). Only releases from the configured address can be installed.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::download::Cancel;
use slimllm_core::setup::download_client;
use slimllm_core::updates::{self, Offer};

use crate::server::SlimServer;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const OFF: &str = "Update checking is off (`[updates] feed` is empty in slimllm.toml).";

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InstallParams {
    /// The version to install, exactly as `update_status` reported it.
    pub version: String,
}

fn said(text: String, data: serde_json::Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = Some(data);
    result
}

fn failed(text: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text)])
}

fn by_hand(offer: &Offer) -> String {
    format!(
        "It has no update file for this computer; download it from {}.",
        offer.page
    )
}

impl SlimServer {
    async fn newest(&self) -> Result<Option<Offer>, String> {
        let client = download_client().map_err(|e| e.to_string())?;
        updates::check(&client, &self.ctx.config.updates.feed, CURRENT).await
    }
}

#[tool_router(router = updates_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Ask whether a newer SlimLLM has been released, like the check the desktop app makes when it opens. Reports the running version, and the newer version with its release notes when there is one. Downloads nothing.",
        annotations(
            title = "Check for an update",
            read_only_hint = true,
            open_world_hint = true
        )
    )]
    async fn update_status(&self) -> CallToolResult {
        if self.ctx.config.updates.feed.is_empty() {
            return said(OFF.to_owned(), json!({ "current": CURRENT, "offer": null }));
        }
        match self.newest().await {
            Ok(Some(offer)) => {
                let how = if offer.can_install() {
                    String::new()
                } else {
                    format!(" {}", by_hand(&offer))
                };
                said(
                    format!(
                        "SlimLLM {} is available (this is {CURRENT}).{how}\n{}",
                        offer.version, offer.notes
                    ),
                    json!({
                        "current": CURRENT,
                        "offer": offer,
                        "can_install": offer.can_install(),
                    }),
                )
            }
            Ok(None) => said(
                format!("SlimLLM {CURRENT} is up to date."),
                json!({ "current": CURRENT, "offer": null }),
            ),
            Err(error) => failed(format!("Could not check: {error}")),
        }
    }

    #[tool(
        description = "Download the newer SlimLLM reported by `update_status` and put it in place of this one, like the app's \"Update and restart\". Ask the user before calling it. Running windows and servers (including this one) keep the old version until they are started again.",
        annotations(
            title = "Install an update",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn update_install(
        &self,
        Parameters(params): Parameters<InstallParams>,
    ) -> CallToolResult {
        if self.ctx.config.updates.feed.is_empty() {
            return said(OFF.to_owned(), json!({ "installed": null }));
        }
        let offer = match self.newest().await {
            Ok(Some(offer)) if offer.version == params.version => offer,
            Ok(Some(offer)) => {
                return failed(format!(
                    "The version on offer is {}, not {}.",
                    offer.version, params.version
                ));
            }
            Ok(None) => return failed(format!("SlimLLM {CURRENT} is up to date.")),
            Err(error) => return failed(format!("Could not check: {error}")),
        };
        if !offer.can_install() {
            return failed(by_hand(&offer));
        }
        let staging = self.ctx.paths.data_dir().join("update-mcp");
        let result = async {
            let client = download_client().map_err(|e| e.to_string())?;
            let folder = updates::program_dir()?;
            updates::install(&client, &offer, &folder, &staging, &Cancel::new(), &|_| {}).await
        }
        .await;
        match result {
            Ok(files) => said(
                format!(
                    "Installed SlimLLM {}. Start SlimLLM again to use it.",
                    offer.version
                ),
                json!({ "installed": offer.version, "files": files }),
            ),
            Err(error) => failed(format!("Not installed: {error}")),
        }
    }
}
