//! The Images tools that make a finished picture again: better (24 GB cards), or larger.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use slimllm_image::ImageError;

use super::params::{ImageImproveParams, ImageUpscaleParams};
use super::util::{error_text, started_json};
use crate::server::SlimServer;

const UNAVAILABLE: &str = "Image tools are unavailable: Images is switched off or could not start.";
const GET_IT: &str = " Get it with models_get id qwen-image-2.1-omni-improve.";

fn fail(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

#[tool_router(router = images_improve_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Make a finished picture 2, 4, 6 or 8 times as wide and tall (resolution upscale) as a new turn below it; the original stays. The model (64 MB) is downloaded at the first use; it unloads nothing. 6x and 8x are resampled from the 4x result. Returns at once; follow with image_status wait_seconds.",
        annotations(
            title = "Upscale picture",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_upscale(
        &self,
        Parameters(params): Parameters<ImageUpscaleParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        let images = runtime.images();
        let turn = match params.turn {
            Some(turn) => turn,
            None => {
                let chat = match images.open(&params.conversation) {
                    Ok(chat) => chat,
                    Err(error) => return fail(error_text(error)),
                };
                match chat.latest_result() {
                    Some(latest) => chat.source_of(latest).id.clone(),
                    None => return fail("That chat has no finished picture."),
                }
            }
        };
        match images
            .upscale(&params.conversation, &turn, params.factor)
            .await
        {
            Ok(started) => CallToolResult::structured(started_json(&started)),
            Err(error) => fail(error_text(error)),
        }
    }

    #[tool(
        description = "Make a better-quality version of a finished picture (slower, about 2 minutes) as a new turn below it; the original stays. Only on graphics cards with 24 GB. The first use needs the Improve model (about 14 GB): if it is missing this says so; get it with models_get id qwen-image-2.1-omni-improve after asking the person. Returns at once; follow with image_status wait_seconds (e.g. 300). Ask the person before starting.",
        annotations(
            title = "Improve picture",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn image_improve(
        &self,
        Parameters(params): Parameters<ImageImproveParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.images else {
            return fail(UNAVAILABLE);
        };
        match runtime
            .images()
            .improve(&params.conversation, params.turn.as_deref())
            .await
        {
            Ok(started) => CallToolResult::structured(started_json(&started)),
            Err(error @ ImageError::NeedsImproveModel) => fail(error_text(error) + GET_IT),
            Err(error) => fail(error_text(error)),
        }
    }
}
