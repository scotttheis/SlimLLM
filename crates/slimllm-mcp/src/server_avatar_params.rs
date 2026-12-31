//! What the tools of `server_avatar_tools` take, and the window orders they become.

use std::collections::BTreeMap;
use std::path::PathBuf;

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use slimllm_core::window::{AvatarOrder, MotionOrder};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AvatarListParams {
    /// summary (the start: names of the main bones, faces, parts, materials and motions, and
    /// what is held now), bones (all), faces (all shapes), parts, materials (with colours) or
    /// motions.
    pub what: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AvatarPoseParams {
    /// Bone name to [x, y, z] degrees, measured from standing with the arms straight out to
    /// the sides. x tips forward, y turns to the character's left, z tips to its right.
    /// Examples: head nodding down [20,0,0]; head turned to its left [0,30,0]; arms hanging:
    /// leftUpperArm [0,0,-75] and rightUpperArm [0,0,75]; arms up: leftUpperArm [0,0,70] and
    /// rightUpperArm [0,0,-70]; elbow bent forward: leftLowerArm [0,-90,0] and rightLowerArm
    /// [0,90,0]; thigh lifted forward: leftUpperLeg [-80,0,0]; knee bent: leftLowerLeg
    /// [80,0,0].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bones: Option<BTreeMap<String, [f32; 3]>>,
    /// Face name to strength from 0 to 1, any mix: {"happy":0.8,"blinkLeft":1}. Common ones:
    /// happy, sad, angry, surprised, relaxed, blink, aa (mouth open).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<BTreeMap<String, f32>>,
    /// Moves the whole character, in metres: [to its left, up, forward].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<[f32; 3]>,
    /// Turns the whole character, in degrees to its left. 180 shows its back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<f32>,
    /// Seconds to get there; 0.5 when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
    /// Seconds to stay, then it goes back by itself. Left out: it stays until released.
    #[serde(skip_serializing)]
    pub hold: Option<f32>,
    /// Let go of these first: bone or face names, "place", or "all" to stand normally again.
    #[serde(skip_serializing)]
    pub release: Vec<String>,
}

/// One step of a motion.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct MotionStep {
    /// As in avatar_pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bones: Option<BTreeMap<String, [f32; 3]>>,
    /// As in avatar_pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<BTreeMap<String, f32>>,
    /// As in avatar_pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<[f32; 3]>,
    /// As in avatar_pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<f32>,
    /// Seconds to get there; 0.5 when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
    /// Seconds to stay before the next step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<f32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AvatarMotionParams {
    /// Play a motion by name. Ready-made: sit, dance, jump, spin, cheer, stretch, look-around,
    /// salute, hands-up, walk, middle-finger, v-sign, okay, thumbs-up, palm
    /// (stop, talk to the hand), beckon, point-at-you, cute, alluring, you-thought, slow-clap, thumbs-down, innocent, villain, watching-you, cursed-thumbs-up, eye-roll, glitch, facepalm, finger-guns, air-quotes, mock-apology, bonk, heart-hands, clap, finger-heart, shaka, raised-fist, hands-on-hips, hands-over-face, finger-salute (the same as salute), prayer, finger-wag. Only in an outfit with wings or a tail: wings-flap, wings-open and wings-fold (both stay), tail-swish. Gestures: wave, nod, shake (the head), shrug, think, point,
    /// bow, arms-crossed (with -f for the female way). Or one that was kept.
    pub play: Option<String>,
    /// Or write a new motion: poses, one after the other. Afterwards it stands normally.
    pub steps: Vec<MotionStep>,
    /// Over and over until stopped.
    pub repeat: Option<bool>,
    /// End the motion that is playing.
    pub stop: bool,
    /// Keep `steps` or `import` under this name, for any avatar and any later time.
    pub save_as: Option<String>,
    /// With save_as: replace a kept motion of the same name.
    pub replace: bool,
    /// Play a motion file from this computer: the full path of a .vrma file.
    pub import: Option<PathBuf>,
    /// Delete the kept motion of this name.
    pub delete: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AvatarMaterial {
    /// Back to how the file has it, before the changes beside it.
    pub reset: bool,
    /// "#rrggbb". It tints the material's picture; send plain too for exactly this colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// True: without its picture, the colour alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plain: Option<bool>,
    /// 0 is invisible, 1 solid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// Light it gives off, "#rrggbb"; "#000000" for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<String>,
    /// Colour of its shadow side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shade: Option<String>,
    /// Colour of its outline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<String>,
    /// Colour of the light on its edges.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rim: Option<String>,
    /// Put a picture from this computer on it: the full path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AvatarLight {
    /// Degrees around the character, seen by the viewer: 0 is from the viewer, 90 from the
    /// right, 180 from behind.
    pub turn: f32,
    /// Degrees up.
    pub tilt: f32,
    /// "#rrggbb"; white when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// 1 is normal, 0 dark, at most 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AvatarLookParams {
    /// Everything of the look back to normal, before the changes beside it.
    pub reset: bool,
    /// Parts to show again: names from avatar_list (parts), or "all".
    pub show: Vec<String>,
    /// Parts to hide, for example clothes or hair.
    pub hide: Vec<String>,
    /// Material name (avatar_list) to what changes about it.
    pub materials: BTreeMap<String, AvatarMaterial>,
    /// The one light: where it comes from, its colour and its strength.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<AvatarLight>,
    /// Look at this place in the picture: [x, y] from -1 (left, bottom) to 1 (right, top).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eyes: Option<[f32; 2]>,
    /// Let the eyes go back to the mouse or the viewer.
    pub eyes_free: bool,
    /// What it does by itself, on or off: blinking, breathing, swaying, eyes, lip-sync, moods,
    /// hair (hair and cloth swing).
    pub switches: BTreeMap<String, bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AvatarOutfitParams {
    /// The outfit to change into: its name or one of its hints, or Everyday for the usual
    /// clothes. Left out: nothing changes; it tells what is worn and which outfits there are.
    pub outfit: Option<String>,
}

pub fn value(params: &impl Serialize) -> Result<Value, String> {
    serde_json::to_value(params).map_err(|error| error.to_string())
}

impl AvatarPoseParams {
    pub fn order(self) -> Result<AvatarOrder, String> {
        let moves = self.bones.is_some()
            || self.faces.is_some()
            || self.place.is_some()
            || self.turn.is_some();
        Ok(AvatarOrder::Pose {
            step: if moves { Some(value(&self)?) } else { None },
            hold: self.hold,
            release: self.release,
        })
    }
}

impl AvatarMotionParams {
    pub fn order(self) -> Result<AvatarOrder, String> {
        Ok(AvatarOrder::Motion(MotionOrder {
            play: self.play,
            steps: self.steps.iter().map(value).collect::<Result<_, _>>()?,
            repeat: self.repeat,
            stop: self.stop,
            save_as: self.save_as,
            replace: self.replace,
            import: self.import,
            delete: self.delete,
        }))
    }
}

impl AvatarOutfitParams {
    pub fn order(self) -> AvatarOrder {
        AvatarOrder::Outfit {
            outfit: self.outfit,
        }
    }
}

impl AvatarListParams {
    pub fn order(self) -> AvatarOrder {
        AvatarOrder::List {
            what: self.what.unwrap_or_else(|| "summary".to_owned()),
        }
    }
}
