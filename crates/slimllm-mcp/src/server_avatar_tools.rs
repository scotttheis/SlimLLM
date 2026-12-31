//! Full control of the Assistant tab's character: what there is (`avatar_list`), poses and
//! faces (`avatar_pose`), motions (`avatar_motion`), looks (`avatar_look`) and clothes
//! (`avatar_outfit`). The open window does the work. The same five are offered to the model that chats in that tab
//! ([`AvatarTools`]), which may touch files on this computer only with full access.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, JsonObject, Tool};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde_json::Value;
use slimllm_core::window::{self, AvatarOrder, AvatarReply, Request};

use crate::http::over_http;
use crate::server::SlimServer;
use crate::server_avatar_params::{
    AvatarListParams, AvatarLookParams, AvatarMotionParams, AvatarOutfitParams, AvatarPoseParams,
    value,
};
use crate::server_window::{NO_WINDOW, failed, said};

/// Loading a big character takes a few seconds on a slow disk.
const REPLY_WAIT: Duration = Duration::from_secs(20);
/// A pose is waited for, so that a picture shows it; but not longer than this.
const POSE_WAIT: f32 = 6.0;

/// What the chatting model is told while it has the tools.
pub const INSTRUCTIONS: &str = "The user sees you as a 3D character beside this chat. The \
    avatar_ tools move it. When the user asks you to do something with your body, face, \
    clothes or colours, call them right away and then answer in a sentence or two; do not \
    only describe the movement. Do not call them when nobody asks for a movement; tags are \
    for that.";

/// Hands the order to the open window and waits for its answer.
async fn ask(dir: &Path, order: AvatarOrder) -> Result<AvatarReply, String> {
    if window::read_state(dir).is_none() {
        return Err(NO_WINDOW.to_owned());
    }
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    window::push_request(dir, &Request::AvatarOrder { id, order })
        .map_err(|error| format!("Could not ask the window: {error}"))?;
    let file = window::avatar_reply_file(dir, id);
    let started = Instant::now();
    while started.elapsed() < REPLY_WAIT {
        if let Ok(bytes) = std::fs::read(&file) {
            let _ = std::fs::remove_file(&file);
            let reply: AvatarReply = serde_json::from_slice(&bytes)
                .map_err(|error| format!("The window's answer cannot be read: {error}"))?;
            if let Some(error) = reply.error {
                return Err(error);
            }
            let seconds = reply.seconds.clamp(0.0, POSE_WAIT);
            tokio::time::sleep(Duration::from_secs_f32(seconds)).await;
            return Ok(reply);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err("The window did not answer in time.".to_owned())
}

impl SlimServer {
    async fn avatar_order(
        &self,
        context: &RequestContext<RoleServer>,
        order: Result<AvatarOrder, String>,
    ) -> CallToolResult {
        if over_http(&context.extensions) {
            return failed("The avatar is moved on its own computer, so this is not for HTTP.");
        }
        let order = match order {
            Ok(order) => order,
            Err(error) => return failed(error),
        };
        match ask(self.ctx.paths.data_dir(), order).await {
            Ok(reply) if reply.data.is_null() => {
                CallToolResult::success(vec![ContentBlock::text(reply.text)])
            }
            Ok(reply) => said(reply.text, reply.data),
            Err(error) => failed(format!("Not done: {error}")),
        }
    }
}

#[tool_router(router = avatar_control_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "List what can be moved or changed on the Assistant tab's 3D character: bones, face shapes, clothes and other parts, materials with their colours, motions. Start with the summary. The names differ from avatar to avatar. Needs an open window.",
        annotations(
            title = "What the avatar can do",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_list(
        &self,
        Parameters(params): Parameters<AvatarListParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.avatar_order(&context, Ok(params.order())).await
    }

    #[tool(
        description = "Pose the Assistant tab's 3D character: turn any bones, mix any face shapes, move or turn the whole character. It goes there smoothly and stays until released, or for `hold` seconds. The other bones go on moving by themselves. For a known movement (wave, sit, dance) use avatar_motion. Look at the result with avatar_picture. Needs an open window.",
        annotations(
            title = "Pose the avatar",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_pose(
        &self,
        Parameters(params): Parameters<AvatarPoseParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.avatar_order(&context, params.order()).await
    }

    #[tool(
        description = "Make the Assistant tab's 3D character move: play a motion by name (wave, nod, shake, shrug, bow, point, sit, dance, jump, spin, cheer, walk and more) or a mood by name (happy, laughing, sad, hungry, smug, wink, blushing and more), or write a new one as steps, stop it, keep it under a name, import a .vrma motion file, or delete a kept one. Needs an open window.",
        annotations(
            title = "Move the avatar",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn avatar_motion(
        &self,
        Parameters(params): Parameters<AvatarMotionParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.avatar_order(&context, params.order()).await
    }

    #[tool(
        description = "Change how the Assistant tab's 3D character looks: hide or show parts, change the colour, opacity or picture of any material, the light, where the eyes look, and what it does by itself (blinking, breathing, swaying, eyes, lip-sync, moods, hair). Lasts until the avatar is changed or the window closes; the file is never changed. The camera and the background are in avatar_set. Needs an open window.",
        annotations(
            title = "Change the avatar's look",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_look(
        &self,
        Parameters(params): Parameters<AvatarLookParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let order = value(&params).map(AvatarOrder::Look);
        self.avatar_order(&context, order).await
    }

    #[tool(
        description = "Change the clothes of the Assistant tab's 3D character, or without `outfit` tell what it wears and which outfits there are, with their hints. Use it when the user asks for other clothes or suggests something that calls for one of the outfits (exercise, bedtime). A hint works as a name too. Needs an open window.",
        annotations(
            title = "Change the avatar's clothes",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_outfit(
        &self,
        Parameters(params): Parameters<AvatarOutfitParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.avatar_order(&context, Ok(params.order())).await
    }
}

const LIST: &str = "avatar_list";
const POSE: &str = "avatar_pose";
const MOTION: &str = "avatar_motion";
const LOOK: &str = "avatar_look";
const OUTFIT: &str = "avatar_outfit";

/// The five tools for the model that chats in the Assistant tab. They run without asking:
/// they only move the character.
#[derive(Clone, Debug)]
pub struct AvatarTools {
    data_dir: PathBuf,
    /// Files outside the app's own folder may be read.
    files: bool,
}

fn params<T: serde::de::DeserializeOwned>(args: &JsonObject) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|error| error.to_string())
}

impl AvatarTools {
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>, files: bool) -> Self {
        Self {
            data_dir: data_dir.into(),
            files,
        }
    }

    #[must_use]
    pub fn handles(name: &str) -> bool {
        [LIST, POSE, MOTION, LOOK, OUTFIT].contains(&name)
    }

    #[must_use]
    pub fn tools() -> Vec<(String, Tool)> {
        let all = SlimServer::avatar_control_router().list_all();
        all.into_iter().map(|t| (t.name.to_string(), t)).collect()
    }

    /// Runs one call and returns what the model receives.
    pub async fn call(&self, name: &str, args: &JsonObject) -> Result<String, String> {
        const NO_FILES: &str = "a file on this computer can only be used with full access: the \
             user turns that on with the Assistant button under the message box";
        let order = match name {
            LIST => params::<AvatarListParams>(args)?.order(),
            POSE => params::<AvatarPoseParams>(args)?.order()?,
            MOTION => {
                let params: AvatarMotionParams = params(args)?;
                if params.import.is_some() && !self.files {
                    return Err(NO_FILES.to_owned());
                }
                params.order()?
            }
            LOOK => {
                let params: AvatarLookParams = params(args)?;
                let picture = params.materials.values().any(|m| m.picture.is_some());
                if picture && !self.files {
                    return Err(NO_FILES.to_owned());
                }
                AvatarOrder::Look(value(&params)?)
            }
            OUTFIT => params::<AvatarOutfitParams>(args)?.order(),
            _ => return Err(format!("there is no tool named '{name}'")),
        };
        // Asked what there is: the names are in the data, not in the sentence.
        let lists = matches!(
            order,
            AvatarOrder::List { .. } | AvatarOrder::Outfit { outfit: None }
        );
        let reply = ask(&self.data_dir, order).await?;
        Ok(if lists {
            reply.data.to_string()
        } else {
            reply.text
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn args(value: Value) -> JsonObject {
        value.as_object().cloned().unwrap()
    }

    /// Answers like the window, and returns what it was told.
    async fn window(dir: PathBuf, data: Value) -> AvatarOrder {
        loop {
            for request in window::take_requests(&dir) {
                if let Request::AvatarOrder { id, order } = request {
                    let reply = AvatarReply {
                        text: "Done.".into(),
                        data,
                        ..AvatarReply::default()
                    };
                    let file = window::avatar_reply_file(&dir, id);
                    std::fs::write(file, serde_json::to_vec(&reply).unwrap()).unwrap();
                    return order;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn the_chatting_models_calls_reach_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let tools = AvatarTools::new(dir.path(), false);
        let pose = args(json!({ "bones": { "head": [20, 0, 0] }, "hold": 2 }));
        let closed = tools.call(POSE, &pose).await.unwrap_err();
        assert!(closed.contains("No SlimLLM window"), "{closed}");
        let state = window::WindowState {
            pid: std::process::id(),
            ..window::WindowState::default()
        };
        window::write_state(dir.path(), &state).unwrap();
        let told = tokio::spawn(window(dir.path().to_path_buf(), Value::Null));
        assert_eq!(tools.call(POSE, &pose).await.unwrap(), "Done.");
        let AvatarOrder::Pose { step, hold, .. } = told.await.unwrap() else {
            panic!("another order");
        };
        assert_eq!(step, Some(json!({ "bones": { "head": [20.0, 0.0, 0.0] } })));
        assert_eq!(hold, Some(2.0));
    }

    #[tokio::test]
    async fn without_a_name_the_model_gets_the_outfit_names() {
        let dir = tempfile::tempdir().unwrap();
        let tools = AvatarTools::new(dir.path(), false);
        let state = window::WindowState {
            pid: std::process::id(),
            ..window::WindowState::default()
        };
        window::write_state(dir.path(), &state).unwrap();
        let data = json!({ "wearing": "Everyday", "outfits": [{ "name": "Yoga" }] });
        for (asked, expected) in [(json!({}), "Yoga"), (json!({ "outfit": "gym" }), "Done.")] {
            let told = tokio::spawn(window(dir.path().to_path_buf(), data.clone()));
            let said = tools.call(OUTFIT, &args(asked)).await.unwrap();
            assert!(said.contains(expected), "{said}");
            told.await.unwrap();
        }
    }

    #[tokio::test]
    async fn files_need_full_access() {
        let tools = AvatarTools::new("nowhere", false);
        let motion = args(json!({ "import": "C:/secret.vrma" }));
        assert!(
            tools
                .call(MOTION, &motion)
                .await
                .unwrap_err()
                .contains("full access")
        );
        let look = args(json!({ "materials": { "skin": { "picture": "C:/a.png" } } }));
        assert!(
            tools
                .call(LOOK, &look)
                .await
                .unwrap_err()
                .contains("full access")
        );
        let names: Vec<String> = AvatarTools::tools().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names.len(), 5);
        assert!(names.iter().all(|name| AvatarTools::handles(name)));
    }
}
