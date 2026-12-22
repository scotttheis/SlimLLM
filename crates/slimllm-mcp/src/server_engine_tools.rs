//! The tools that load models and start, stop or open things.

use super::*;

#[tool_router(router = engine_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "Load a model into the engine now and wait until it is ready (up to wait_seconds, default 180; large models take a minute). Not needed before chat: a request that names a model loads it too. Needs a running engine (start_engine).",
        annotations(
            title = "Load model",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(super) async fn load_model(
        &self,
        Parameters(params): Parameters<LoadModelParams>,
    ) -> CallToolResult {
        if let Err(error) = self.free_gpu_for_chat().await {
            return tool_error(error);
        }
        let router = match self.router() {
            Ok(router) => router,
            Err(error) => return tool_error(error),
        };
        if let Err(error) = router.load(&params.model).await {
            return tool_error(error);
        }
        let model = &params.model;
        self.used_by_caller(model);
        let wait = params.wait_seconds.unwrap_or(180).min(600);
        if wait == 0 {
            return done(format!("Loading {model}."));
        }
        match wait_until_loaded(&router, model, Duration::from_secs(wait)).await {
            LoadOutcome::Loaded => done(format!("Loaded {model}; it is ready.")),
            LoadOutcome::StillLoading => done(format!(
                "Loading {model}: not finished after {wait} s. engine_status shows `loaded` when it is ready."
            )),
            LoadOutcome::Failed => tool_error(format!(
                "{model} did not load: the engine stopped loading it. recent_errors and the engine log (engine_status: engine_log) say why."
            )),
        }
    }

    #[tool(
        description = "Unload a model from the engine to free GPU memory.",
        annotations(
            title = "Unload model",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(super) async fn unload_model(
        &self,
        Parameters(params): Parameters<ModelParams>,
    ) -> CallToolResult {
        match self.router() {
            Ok(router) => match router.unload(&params.model).await {
                Ok(()) => done(format!("Unloaded {}.", params.model)),
                Err(error) => tool_error(error),
            },
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Start the SlimLLM engine in the background (same as `slimllm start`). Does nothing if it already runs.",
        annotations(
            title = "Start engine",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(super) async fn start_engine(&self) -> CallToolResult {
        if let Err(error) = self.free_gpu_for_chat().await {
            return tool_error(error);
        }
        let ctx = &self.ctx;
        match control::start(
            &ctx.config,
            ctx.config_path.as_deref(),
            &ctx.paths,
            &ctx.exe,
        )
        .await
        {
            Ok(report) => json_result(&report),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Open a visible terminal window on this computer with a SlimLLM chat that has FULL ACCESS (the app's CLI button): the local model works in [client] work_dir (reading the chosen agents file only with use_agents_file) and can change files and run commands without asking. The person at the computer types in it.",
        annotations(
            title = "Open full-access CLI",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    pub(super) async fn open_cli(
        &self,
        Parameters(params): Parameters<OpenCliParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        // Full access is for the person at this computer (Rule 16): never from the network,
        // not even from the key-less loopback HTTP server (any local program can reach it).
        if crate::http::over_http(&context.extensions) {
            return tool_error(
                "open_cli is not available over HTTP: the full-access CLI opens only for the \
                 person at this computer (stdio MCP, the app's CLI button or `slimllm tui \
                 --full-access`).",
            );
        }
        let ctx = &self.ctx;
        let dir = ctx.config.client.work_dir();
        let agents = if params.use_agents_file == Some(true) {
            let chosen =
                slimllm_core::chat_tools::ChatTools::load(ctx.paths.data_dir()).agents_file;
            if chosen.is_none() {
                return tool_error("No agents file is chosen: set one with set_chat_tools.");
            }
            chosen
        } else {
            None
        };
        match slimllm_core::cli_window::open(
            &ctx.exe,
            ctx.config_path.as_deref(),
            &dir,
            params.model.as_deref(),
            agents.as_deref(),
        ) {
            Ok(()) => done(format!("CLI opened in {}.", dir.display())),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Stop the SlimLLM engine (same as `slimllm stop`). Other programs using it lose access until it is started again.",
        annotations(
            title = "Stop engine",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(super) async fn stop_engine(&self) -> CallToolResult {
        match control::stop(&self.ctx.paths).await {
            Ok(report) => json_result(&report),
            Err(error) => tool_error(error),
        }
    }
}
