//! The Assistant tab's character over MCP (Rule 17): which one it is, how it is seen, and a
//! picture of it. The open window draws it, so most of this goes through
//! `slimllm_core::window`.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::gestures::{CASTS, IDS, MOODS};
use slimllm_core::panes::{self, ViewChange};
use slimllm_core::window::{self, AvatarChange, LIGHTINGS, Request};

use crate::http::over_http;
use crate::server::SlimServer;
pub(crate) use crate::server_avatar_now::known;
use crate::server_avatar_now::{gesture_at, saved_off};
use crate::server_background::BackgroundParams;
use crate::server_window::{NO_WINDOW, failed, said, wait_for_window};

/// Loading a big character takes a few seconds on a slow disk.
const PICTURE_WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AvatarSetParams {
    /// The character: a name from `avatars` in avatar_get. Empty text means none. Saved.
    pub avatar: Option<String>,
    /// Go back to the front view, head to knees (before the changes below).
    #[serde(default)]
    pub reset_view: bool,
    /// Degrees around the character, -180 to 180. 0 is its front, 180 its back.
    pub turn: Option<f32>,
    /// Degrees above (positive) or below level, -60 to 60.
    pub tilt: Option<f32>,
    /// 1 shows head to knees, up to 6 the face, down to 0.5 the whole body.
    pub zoom: Option<f32>,
    /// Where the character stands: 0 is the middle, 1 half the picture to the right, -1 to the
    /// left. More than 1 only counts when zoomed in.
    pub move_x: Option<f32>,
    /// The same for up (positive) and down.
    pub move_y: Option<f32>,
    /// True: the character stands still (no breathing, blinking or moving eyes). False: it
    /// moves again. Saved.
    pub paused: Option<bool>,
    /// True: its eyes and head follow the mouse. False: it looks at the viewer. Saved.
    pub follow_mouse: Option<bool>,
    /// How the character is lit: `none` (SlimLLM's soft light), `flat` (only the paint),
    /// `solid`, `material` (Material Preview) or `rendered` (casts shadows), the last three as
    /// in Blender; or a staged light: `studio`, `rembrandt`, `rim`, `sunset`, `moonlight`,
    /// `neon`, `noir`, `toon`, `clay`. Saved.
    pub lighting: Option<String>,
    /// True: the model that chats in the Assistant tab may move the character (avatar_list,
    /// avatar_pose, avatar_motion, avatar_look, avatar_outfit). False: it only talks. Saved.
    pub model_moves: Option<bool>,
    /// Make one gesture now, switched on or not: a name from `gestures` in avatar_get.
    pub gesture: Option<String>,
    /// Show one mood for a few seconds, to see it: a name from `moods` in avatar_get.
    pub mood: Option<String>,
    /// The gestures that replies do not set off, replacing the list before. Empty switches
    /// all on. Saved.
    pub gestures_off: Option<Vec<String>>,
    /// Which gestures the chosen avatar's replies use: `male`, `female` or `both`.
    /// Saved for that avatar.
    pub gesture_cast: Option<String>,
    /// The chosen avatar's personality: a name from personalities in avatar_get, or
    /// Default. Saved for that avatar.
    pub personality: Option<String>,
    /// The voice the chosen avatar speaks with: a name from voice_list, empty text to take
    /// it away. With a personality other than Default it is that personality's. Saved.
    pub voice: Option<String>,
    /// The background behind the character. Saved.
    pub background: Option<BackgroundParams>,
}

#[tool_router(router = avatar_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Read the Assistant tab's 3D character: which one is chosen, the available ones, and in the open window whether it is ready (or why not), its title, authors and license, how it is seen (turn, tilt, zoom, move_x, move_y), the gesture it is making, the gestures there are (female ones end in -f), the moods that can be tried, which are switched off and whether it uses the male ones, the female ones or both, the personality it has, the voice it speaks with (null: Voice's own), the background behind it and all the written ones (change them with save_personality and delete_personality), whether it follows the mouse, whether it is paused, whether it is talking (its mouth follows what Voice says), and the clothes: outfit (what it wears) and outfits (all there are; change them with avatar_outfit).",
        annotations(
            title = "Read the avatar",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_get(&self, context: RequestContext<RoleServer>) -> CallToolResult {
        self.avatar_now(over_http(&context.extensions))
    }

    #[tool(
        description = "Choose the Assistant tab's 3D character, or change how it is seen: turn, tilt, zoom, where it stands (move_x, move_y), or back to the front view; let it follow the mouse or not; let the chatting model move it or not; or pause its own movements (breathing, blinking, eyes); make a gesture, show a mood for a few seconds, switch gestures off so that replies do not set them off, or choose whether this avatar uses the male gestures, the female ones or both, or give it a personality or a voice; or set the background behind it (a picture, a moving GIF or WebP, a video, or a slideshow from folders that may differ by time of day, with an optional slow drift). The choice, the personality, the voice, following, the pause and the switched-off gestures are saved, the view lasts until the window closes; all but the choice and the switches need an open window. To show the tab, use view_settings with tab \"assistant\".",
        annotations(
            title = "Change the avatar",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_set(
        &self,
        Parameters(params): Parameters<AvatarSetParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        if over_http(&context.extensions) {
            return failed("avatar_set loads files on this computer, so it is not for HTTP.");
        }
        for (name, value, limits) in [
            ("turn", params.turn, -180.0..=180.0),
            ("tilt", params.tilt, -60.0..=60.0),
            ("zoom", params.zoom, 0.5..=6.0),
            ("move_x", params.move_x, -15.0..=15.0),
            ("move_y", params.move_y, -15.0..=15.0),
        ] {
            if value.is_some_and(|value| !limits.contains(&value)) {
                return failed(format!(
                    "Nothing was changed: {name} must be from {} to {}.",
                    limits.start(),
                    limits.end()
                ));
            }
        }
        let unknown = params
            .gesture
            .iter()
            .chain(params.gestures_off.iter().flatten());
        if let Some(name) = unknown.into_iter().find(|name| gesture_at(name).is_none()) {
            return failed(format!(
                "Nothing was changed: no gesture named '{name}'; known: {}",
                IDS.join(", ")
            ));
        }
        let mood = match params.mood.as_deref() {
            None => None,
            Some(name) => match MOODS.iter().position(|known| *known == name) {
                Some(at) => Some(at),
                None => {
                    return failed(format!(
                        "Nothing was changed: no mood named '{name}'; known: {}",
                        MOODS.join(", ")
                    ));
                }
            },
        };
        let lighting = match params.lighting.as_deref() {
            None => None,
            Some(name) => match LIGHTINGS.iter().position(|known| *known == name) {
                Some(at) => Some(at),
                None => {
                    return failed(format!(
                        "Nothing was changed: no lighting named '{name}'; known: {}",
                        LIGHTINGS.join(", ")
                    ));
                }
            },
        };
        let cast = params.gesture_cast.as_deref();
        if cast.is_some_and(|cast| !CASTS.contains(&cast)) {
            return failed("Nothing was changed: gesture_cast must be male, female or both.");
        }
        let dir = self.ctx.paths.data_dir();
        let view = AvatarChange {
            reset_view: params.reset_view,
            turn: params.turn,
            tilt: params.tilt,
            zoom: params.zoom,
            move_x: params.move_x,
            move_y: params.move_y,
            follow_mouse: params.follow_mouse,
            paused: params.paused,
            model_moves: params.model_moves,
            gesture: params.gesture.as_deref().and_then(gesture_at),
            mood,
            lighting,
        };
        let open = window::read_state(dir).is_some();
        if view != AvatarChange::default() && !open {
            return failed(format!("Nothing was changed. {NO_WINDOW}"));
        }
        let name = params.avatar.map(|name| name.trim().to_owned());
        if let Some(name) = name.as_ref().filter(|name| !name.is_empty())
            && let Err(error) = known(dir, name)
        {
            return failed(error);
        }
        if let Some(voice) = &params.voice
            && let Err(error) = self.avatar_voice_known(voice)
        {
            return failed(error);
        }
        let background = match params.background.as_ref().map(|b| b.applied(dir)) {
            None => None,
            Some(Ok(set)) => Some(set),
            Some(Err(error)) => return failed(error),
        };
        let mut personas = None;
        if params.personality.is_some() || params.gestures_off.is_some() || params.voice.is_some() {
            let avatar = match name.clone() {
                Some(avatar) => Some(avatar),
                None => match panes::view(dir) {
                    Ok(saved) => saved.avatar,
                    Err(error) => return failed(format!("Could not read the settings: {error}")),
                },
            };
            let avatar = avatar.filter(|a| !a.is_empty());
            match crate::server_personality::changes(
                dir,
                avatar.as_deref(),
                params.personality.as_deref(),
                params.gestures_off.as_deref(),
                &saved_off(dir, avatar.as_deref()),
                params.voice.as_deref(),
            ) {
                Ok(changed) => personas = changed,
                Err(error) => return failed(error),
            }
        }
        // A personality other than Default keeps the switched-off gestures itself.
        let gestures_off = match &personas {
            Some(changed) if changed.took_gestures => None,
            _ => params.gestures_off.clone(),
        };
        // Default's go to the avatar itself, when one is chosen.
        let mut gestures_by = None;
        let gestures_off = match gestures_off {
            None => None,
            Some(off) => {
                let saved = match panes::view(dir) {
                    Ok(saved) => saved,
                    Err(error) => return failed(format!("Could not read the settings: {error}")),
                };
                match name.clone().or(saved.avatar).filter(|a| !a.is_empty()) {
                    Some(avatar) => {
                        let mut by = saved.gestures_by.unwrap_or_default();
                        by.insert(avatar, off);
                        gestures_by = Some(by);
                        None
                    }
                    None => Some(off),
                }
            }
        };
        let casts = match cast {
            None => None,
            Some(cast) => {
                let saved = match panes::view(dir) {
                    Ok(saved) => saved,
                    Err(error) => return failed(format!("Could not read the settings: {error}")),
                };
                let avatar = name.clone().or(saved.avatar).filter(|a| !a.is_empty());
                let Some(avatar) = avatar else {
                    return failed("Nothing was changed: no avatar is chosen.");
                };
                let mut casts = saved.gesture_casts.unwrap_or_default();
                casts.insert(avatar, cast.to_owned());
                Some(casts)
            }
        };
        let mut done = Ok(());
        let personalities_changed = personas.as_ref().map(|_| true);
        if let Some(changed) = personas
            && let Err(error) = changed.book.save(dir)
        {
            return failed(format!("Could not change the avatar: {error}"));
        }
        let background_changed = background.as_ref().map(|_| true);
        if let Some(set) = background
            && let Err(error) = set.save(dir)
        {
            return failed(format!("Could not save the background: {error}"));
        }
        if name.is_some()
            || background_changed.is_some()
            || gestures_off.is_some()
            || gestures_by.is_some()
            || casts.is_some()
            || personalities_changed.is_some()
        {
            let change = ViewChange {
                avatar: name.clone(),
                gestures_off,
                gesture_casts: casts,
                gestures_by,
                personalities_changed,
                background_changed,
                ..ViewChange::default()
            };
            done = panes::change_view(dir, &change).map(drop);
        }
        if done.is_ok() && view != AvatarChange::default() {
            done = window::push_request(dir, &Request::Avatar(view));
        }
        if let Err(error) = done {
            return failed(format!("Could not change the avatar: {error}"));
        }
        if open {
            wait_for_window(dir, |w| {
                let named = name.as_ref().is_none_or(|name| w.avatar.name == *name);
                let paused = params.paused.is_none_or(|paused| w.avatar.paused == paused);
                let follow = params
                    .follow_mouse
                    .is_none_or(|follow| w.avatar.follow_mouse == follow);
                let lit = lighting.is_none_or(|at| w.avatar.lighting == LIGHTINGS[at]);
                named
                    && paused
                    && follow
                    && lit
                    && w.avatar.state != "loading"
                    && !window::has_requests(dir)
            })
            .await;
        }
        self.avatar_now(false)
    }

    #[tool(
        description = "Get a picture of the Assistant tab's 3D character as it is seen now. Needs an open window; the tab does not have to be showing.",
        annotations(
            title = "Picture of the avatar",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn avatar_picture(&self, context: RequestContext<RoleServer>) -> CallToolResult {
        if over_http(&context.extensions) {
            return failed("avatar_picture shows this computer's window, so it is not for HTTP.");
        }
        let dir = self.ctx.paths.data_dir();
        if window::read_state(dir).is_none() {
            return failed(NO_WINDOW);
        }
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as u64);
        if let Err(error) = window::push_request(dir, &Request::AvatarPicture { id }) {
            return failed(format!("Could not ask the window: {error}"));
        }
        let file = window::avatar_picture_file(dir, id);
        let started = Instant::now();
        while started.elapsed() < PICTURE_WAIT {
            if let Ok(png) = std::fs::read(&file) {
                let _ = std::fs::remove_file(&file);
                let mut result = said("The avatar as it is seen now.", json!({ "shown": true }));
                let picture = slimllm_image::picture::to_base64(&png);
                result
                    .content
                    .push(ContentBlock::image(picture, "image/png"));
                return result;
            }
            let refused = file.with_extension("txt");
            if let Ok(why) = std::fs::read_to_string(&refused) {
                let _ = std::fs::remove_file(&refused);
                return failed(why);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        failed("The window did not answer in time.")
    }
}
