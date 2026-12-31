//! The character, as `window.rs` tells and changes it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvatarNow {
    /// The chosen avatar; empty for none.
    pub name: String,
    /// `none`, `missing` (its file is gone), `waiting` (loads when the tab opens), `loading`,
    /// `ready` or `error`.
    pub state: String,
    pub error: Option<String>,
    /// What the file says about itself.
    pub title: String,
    pub authors: Vec<String>,
    pub license: String,
    /// Degrees, and how close: see [`AvatarChange`].
    pub turn: f32,
    pub tilt: f32,
    pub zoom: f32,
    pub move_x: f32,
    pub move_y: f32,
    /// Its eyes follow the mouse.
    pub follow_mouse: bool,
    /// How it is lit: one of [`LIGHTINGS`].
    pub lighting: String,
    /// It stands still: no breathing, blinking or moving eyes.
    pub paused: bool,
    /// Its mouth follows what Voice is saying right now.
    pub talking: bool,
    /// The gesture it is making now; empty for none.
    pub gesture: String,
    /// The model that chats in the Assistant tab may move it.
    pub model_moves: bool,
    /// The outfit it wears (`crate::closet`); empty until it is there.
    pub outfit: String,
    /// All there are, its usual clothes first; empty when it has no others.
    pub outfits: Vec<String>,
}

/// How the character is seen, and whether it moves; `None` leaves a value as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvatarChange {
    /// Back to the front view, before the rest.
    pub reset_view: bool,
    /// Degrees around the character; 0 is its front.
    pub turn: Option<f32>,
    /// Degrees above level.
    pub tilt: Option<f32>,
    /// 1 shows head to knees, more is closer.
    pub zoom: Option<f32>,
    /// Where it stands in the picture: 1 is half the picture to the right, or up.
    pub move_x: Option<f32>,
    pub move_y: Option<f32>,
    pub paused: Option<bool>,
    /// False: it looks at the viewer instead.
    pub follow_mouse: Option<bool>,
    /// Make a gesture now: its place in `crate::gestures::IDS`.
    pub gesture: Option<usize>,
    /// Show a mood for a moment: its place in `crate::gestures::MOODS`.
    pub mood: Option<usize>,
    /// Whether the model that chats in the Assistant tab may move it.
    pub model_moves: Option<bool>,
    /// How it is lit: its place in [`LIGHTINGS`].
    pub lighting: Option<usize>,
}

/// The ways the character can be lit, as the wheel beside the message box names them.
pub const LIGHTINGS: [&str; 14] = [
    "none",
    "flat",
    "solid",
    "material",
    "rendered",
    "studio",
    "rembrandt",
    "rim",
    "sunset",
    "moonlight",
    "neon",
    "noir",
    "toon",
    "clay",
];

/// What the character is told in detail. The window answers each one: see
/// [`super::avatar_reply_file`]. Poses, looks and steps are as `slimllm-avatar` reads them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "order", rename_all = "snake_case")]
pub enum AvatarOrder {
    /// What there is to move or change.
    List {
        what: String,
    },
    Pose {
        #[serde(default)]
        step: Option<Value>,
        /// Seconds to stay in it; until it is released when left out.
        #[serde(default)]
        hold: Option<f32>,
        /// Bones, faces, `place` or `all` to let go of first.
        #[serde(default)]
        release: Vec<String>,
    },
    Motion(MotionOrder),
    Look(Value),
    /// Put on an outfit by its name or a hint; `None` only tells what there is.
    Outfit {
        #[serde(default)]
        outfit: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionOrder {
    /// A ready-made motion, a kept one or a gesture.
    pub play: Option<String>,
    pub steps: Vec<Value>,
    /// Over and over; `None` is as the motion itself says.
    pub repeat: Option<bool>,
    pub stop: bool,
    /// Keep `steps` or `import` under this name.
    pub save_as: Option<String>,
    pub replace: bool,
    /// A `.vrma` file.
    pub import: Option<PathBuf>,
    pub delete: Option<String>,
}

/// The window's answer to an [`AvatarOrder`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvatarReply {
    pub error: Option<String>,
    pub text: String,
    pub data: Value,
    /// Until the character is there.
    pub seconds: f32,
}
