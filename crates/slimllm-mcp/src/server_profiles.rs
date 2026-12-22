//! MCP tools for model profiles and engine model-folder controls.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::config::{Config, LoadMode, config_file_path, save_default_profile};
use slimllm_core::engine::control;
use slimllm_core::paths::AppPaths;

use crate::server::SlimServer;

fn data(value: impl serde::Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

fn failure(error: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadModeParams {
    /// One of `length`, `default`, or `smart`.
    pub mode: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FolderParams {
    /// Existing folder to use as the GGUF models folder.
    pub folder: std::path::PathBuf,
}

#[tool_router(router = profiles_router, vis = "pub")]
impl SlimServer {
    #[tool(
        description = "List the configured llama-server profiles and their context, GPU and cache settings.",
        annotations(
            title = "List profiles",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_profiles(&self) -> CallToolResult {
        match self.current_config_and_paths() {
            Ok((config, _)) => data(config.profiles),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Set the global model load mode to length, default, or smart, then restart the local engine to apply it. Ask the user to approve this config and engine change first. Requires engine control to be enabled.",
        annotations(
            title = "Set load mode",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_load_mode(
        &self,
        Parameters(params): Parameters<LoadModeParams>,
    ) -> CallToolResult {
        if !self.ctx.config.mcp_server.allow_engine_control {
            return failure("set_load_mode requires [mcp_server] allow_engine_control = true");
        }
        let mode = match params.mode.to_ascii_lowercase().as_str() {
            "length" => LoadMode::Length,
            "default" | "balanced" => LoadMode::Balanced,
            "smart" => LoadMode::Smart,
            _ => return failure("mode must be length, default, or smart"),
        };
        let Some(path) = config_file_path(self.ctx.config_path.as_deref()) else {
            return failure("there is no config file location");
        };
        if let Err(error) = save_default_profile(&path, &mode.profile()) {
            return failure(error);
        }
        let ctx = &self.ctx;
        if let Err(error) = control::stop(&ctx.paths).await {
            return failure(error);
        }
        let (config, paths) = match self.current_config_and_paths() {
            Ok(current) => current,
            Err(error) => return failure(error),
        };
        match control::start(&config, Some(&path), &paths, &ctx.exe).await {
            Ok(report) => data(json!({"mode": params.mode, "engine": report})),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Change the models folder and restart the local engine. The folder must already exist. Ask the user to approve this settings and engine change first. Requires engine control to be enabled.",
        annotations(
            title = "Set models folder",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_models_folder(
        &self,
        Parameters(params): Parameters<FolderParams>,
    ) -> CallToolResult {
        if !self.ctx.config.mcp_server.allow_engine_control {
            return failure("set_models_folder requires [mcp_server] allow_engine_control = true");
        }
        if !params.folder.is_dir() {
            return failure(format!(
                "models folder '{}' does not exist",
                params.folder.display()
            ));
        }
        if let Err(error) = self.ctx.paths.save_models_folder(&params.folder) {
            return failure(error);
        }
        let (config, paths) = match self.current_config_and_paths() {
            Ok(current) => current,
            Err(error) => return failure(error),
        };
        let count = slimllm_core::engine::scan_models_dir(paths.models_dir())
            .map_or(0, |items| items.len());
        let ctx = &self.ctx;
        if let Err(error) = control::stop(&ctx.paths).await {
            return failure(error);
        }
        match control::start(&config, ctx.config_path.as_deref(), &paths, &ctx.exe).await {
            Ok(report) => data(json!({"folder": params.folder, "models": count, "engine": report})),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Restart the local engine to rescan the current models folder. Ask the user to approve this interruption first. Requires engine control to be enabled.",
        annotations(
            title = "Refresh models",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn refresh_models(&self) -> CallToolResult {
        if !self.ctx.config.mcp_server.allow_engine_control {
            return failure("refresh_models requires [mcp_server] allow_engine_control = true");
        }
        let ctx = &self.ctx;
        if let Err(error) = control::stop(&ctx.paths).await {
            return failure(error);
        }
        let (config, paths) = match self.current_config_and_paths() {
            Ok(current) => current,
            Err(error) => return failure(error),
        };
        match control::start(&config, ctx.config_path.as_deref(), &paths, &ctx.exe).await {
            Ok(report) => data(report),
            Err(error) => failure(error),
        }
    }
}

impl SlimServer {
    fn current_config_and_paths(&self) -> slimllm_core::Result<(Config, AppPaths)> {
        let config = match &self.ctx.config_path {
            Some(path) => Config::load(Some(path))?,
            None => self.ctx.config.clone(),
        };
        let paths = AppPaths::resolve(&config)?;
        Ok((config, paths))
    }
}
