//! Images tools for the MCP server: the shared runtime. The tools themselves come in 19.45+;
//! each calls the one `Images` value, like the GUI and the CLI do.

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use slimllm_image::Images;
use slimllm_image::ops_types::State;

use crate::server::{ServerContext, SlimServer};

pub(crate) mod params;
pub(crate) mod tools_improve;
pub(crate) mod tools_make;
pub(crate) mod tools_models;
pub(crate) mod tools_output;
pub(crate) mod tools_saved;
pub(crate) mod util;

/// The same sentence the window shows.
const PICTURE_RUNNING: &str = "A picture is being made. Wait for it, or press Stop in Images.";

/// Shared Images state for all concurrent MCP tool calls.
#[derive(Clone)]
pub(crate) struct ImageRuntime {
    images: Arc<Images>,
}

impl ImageRuntime {
    pub(crate) fn new(images: Arc<Images>) -> Self {
        Self { images }
    }

    pub(crate) fn images(&self) -> &Arc<Images> {
        &self.images
    }
}

/// The real runtime: the real engine and GPU lease, on the server's tokio runtime. `None` when
/// `[images]` is off, there is no tokio runtime, or the dependencies cannot be built (logged).
pub(crate) fn real_runtime(ctx: &ServerContext) -> Option<ImageRuntime> {
    if !ctx.config.images.enabled {
        return None;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!("Images tools are off: the server has no tokio runtime");
        return None;
    };
    match Images::real_deps(
        ctx.paths.clone(),
        ctx.config.clone(),
        ctx.config_path.clone(),
        // As the Images "Keep loaded" box says (0: until `image_release`).
        slimllm_image::worker_types::FOLLOW_SETTING,
        ctx.exe.clone(),
    ) {
        Ok(deps) => Some(ImageRuntime::new(Arc::new(Images::spawn(&handle, deps)))),
        Err(error) => {
            tracing::warn!("Images tools are off: {error}");
            None
        }
    }
}

impl SlimServer {
    /// Builds a server whose Images tools use `images` (tests pass one made with fakes).
    pub fn new_with_images(ctx: ServerContext, images: Arc<Images>) -> slimllm_core::Result<Self> {
        Self::build(
            ctx,
            #[cfg(feature = "audio")]
            None,
            Some(ImageRuntime::new(images)),
        )
    }

    /// Adds the Images tools on top of a server built without them (the eval fixture passes
    /// fakes), honouring `[images] enabled` and `[mcp_server] enabled_tools`.
    #[must_use]
    pub fn with_images(mut self, images: Arc<Images>) -> Self {
        if !self.ctx.config.images.enabled {
            return self;
        }
        let mut router = Self::all_images_router();
        if let Some(names) = &self.ctx.config.mcp_server.enabled_tools {
            for name in router.list_all().into_iter().map(|t| t.name.into_owned()) {
                if !names.contains(&name) {
                    router.remove_route(&name);
                }
            }
        }
        self.tool_router += router;
        self.images = Some(ImageRuntime::new(images));
        self
    }

    /// Every Images tool.
    pub(crate) fn all_images_router() -> ToolRouter<Self> {
        Self::images_router()
            + Self::images_saved_router()
            + Self::images_output_router()
            + Self::images_improve_router()
            + Self::images_models_router()
    }

    /// Before anything that needs Chat's engine: gives back the graphics card this server's
    /// own idle Images holds, and refuses while it is making a picture (a release would
    /// cancel it). A card held by another program is left to that program.
    pub(crate) async fn free_gpu_for_chat(&self) -> Result<(), String> {
        let Some(runtime) = &self.images else {
            return Ok(());
        };
        let images = runtime.images();
        let status = images.status();
        if status.state == State::Working {
            return Err(PICTURE_RUNNING.to_owned());
        }
        if status.holds_gpu || status.loaded || status.state != State::Idle {
            images
                .release()
                .await
                .map_err(|error| format!("Could not free the graphics card: {error}"))?;
        }
        Ok(())
    }

    /// For when the server ends: stops a running picture job and gives the graphics card
    /// back to Chat.
    pub async fn release_images(&self) {
        if let Some(runtime) = &self.images
            && let Err(error) = runtime.images().release().await
        {
            tracing::warn!("could not give the graphics card back at exit: {error}");
        }
    }
}
