//! Where the eyes look, within the limits the file gives: `VRMC_vrm.lookAt` 1.0, and the
//! `firstPerson` part of 0.x files.

use glam::{EulerRot, Quat, Vec3};
use serde_json::Value;

use crate::json::Root;
use crate::model::Model;
use crate::pose::Pose;

/// Between the eyes, from the head bone, when neither the file nor its eyes tell.
const BETWEEN_EYES: Vec3 = Vec3::new(0.0, 0.06, 0.0);

/// How far the eyes go in one direction: looking `most` degrees that way or further gives
/// `turn` (degrees for eye bones, strength for faces).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub most: f32,
    pub turn: f32,
}

impl Range {
    fn of(self, angle: f32) -> f32 {
        // A limit of 0 must not divide by zero; the specification asks for this.
        let most = self.most.max(0.001);
        angle.abs().min(most) / most * self.turn
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookAt {
    /// The faces `lookUp`, `lookDown`, `lookLeft` and `lookRight` move the eyes, not bones.
    pub by_face: bool,
    /// Between the eyes, from the head bone.
    pub from: Option<Vec3>,
    pub inner: Range,
    pub outer: Range,
    pub down: Range,
    pub up: Range,
}

impl Default for LookAt {
    /// For files that say nothing: enough to be seen, and no eye turns out of sight.
    fn default() -> Self {
        let range = Range {
            most: 60.0,
            turn: 20.0,
        };
        Self {
            by_face: false,
            from: None,
            inner: range,
            outer: range,
            down: range,
            up: range,
        }
    }
}

fn number(value: &Value, otherwise: f32) -> f32 {
    let given = value.as_f64().map(|n| n as f32);
    given.filter(|n| n.is_finite()).unwrap_or(otherwise)
}

pub fn read(root: &Root) -> LookAt {
    let new = &root.extensions["VRMC_vrm"]["lookAt"];
    if new.is_object() {
        return read_new(new);
    }
    let old = &root.extensions["VRM"]["firstPerson"];
    if old.is_object() {
        return read_old(old);
    }
    LookAt::default()
}

fn ranges(from: &Value, by_face: bool, names: [&str; 4], keys: [&str; 2]) -> [Range; 4] {
    names.map(|name| Range {
        most: number(&from[name][keys[0]], 90.0).max(0.0),
        turn: number(&from[name][keys[1]], if by_face { 1.0 } else { 10.0 }).max(0.0),
    })
}

fn read_new(from: &Value) -> LookAt {
    let by_face = from["type"].as_str() == Some("expression");
    let offset = from["offsetFromHeadBone"].as_array();
    let names = [
        "rangeMapHorizontalInner",
        "rangeMapHorizontalOuter",
        "rangeMapVerticalDown",
        "rangeMapVerticalUp",
    ];
    let [inner, outer, down, up] = ranges(from, by_face, names, ["inputMaxValue", "outputScale"]);
    LookAt {
        by_face,
        from: offset
            .filter(|offset| offset.len() == 3)
            .map(|offset| Vec3::from_array([0, 1, 2].map(|i| number(&offset[i], 0.0)))),
        inner,
        outer,
        down,
        up,
    }
}

fn read_old(from: &Value) -> LookAt {
    let by_face = from["lookAtTypeName"].as_str() == Some("BlendShape");
    let offset = &from["firstPersonBoneOffset"];
    let names = [
        "lookAtHorizontalInner",
        "lookAtHorizontalOuter",
        "lookAtVerticalDown",
        "lookAtVerticalUp",
    ];
    let [inner, outer, down, up] = ranges(from, by_face, names, ["xRange", "yRange"]);
    LookAt {
        by_face,
        // Forward is the other way in 0.x's own numbers.
        from: offset.is_object().then(|| {
            Vec3::new(
                number(&offset["x"], 0.0),
                number(&offset["y"], 0.0),
                -number(&offset["z"], 0.0),
            )
        }),
        inner,
        outer,
        down,
        up,
    }
}

/// How far the head is turned away from how it was made.
fn head_turn(rest: &Pose, pose: &Pose, head: usize) -> Quat {
    let rotation = |pose: &Pose| pose.world[head].to_scale_rotation_translation().1;
    (rotation(pose) * rotation(rest).inverse()).normalize()
}

/// The direction from between the eyes to `target`, as degrees to the character's left and
/// down. `rest` is any pose in which the head has not been turned.
#[must_use]
pub fn angles(model: &Model, rest: &Pose, pose: &Pose, target: Vec3) -> [f32; 2] {
    let Some(&head) = model.bones.get("head") else {
        return [0.0; 2];
    };
    let eye = |name: &str| model.bones.get(name).map(|&eye| pose.position(eye));
    let between = match (model.look_at.from, eye("leftEye"), eye("rightEye")) {
        (None, Some(left), Some(right)) => (left + right) * 0.5,
        (from, ..) => pose.world[head].transform_point3(from.unwrap_or(BETWEEN_EYES)),
    };
    let to = head_turn(rest, pose, head).inverse() * (target - between);
    if to.length_squared() < 1e-8 {
        return [0.0; 2];
    }
    let level = to.x.hypot(to.z);
    [
        to.x.atan2(to.z).to_degrees(),
        (-to.y).atan2(level).to_degrees(),
    ]
}

/// Turns the eyes that far, within the file's limits. Eyes moved by faces are returned as
/// faces to mix in.
pub fn apply(
    model: &Model,
    rest: &Pose,
    pose: &mut Pose,
    [left, down]: [f32; 2],
) -> Vec<(String, f32)> {
    let look = &model.look_at;
    let vertical = if down > 0.0 { look.down } else { look.up }.of(down);
    if look.by_face {
        let sideways = if left > 0.0 { "lookLeft" } else { "lookRight" };
        let upright = if down > 0.0 { "lookDown" } else { "lookUp" };
        return vec![
            (sideways.to_owned(), look.outer.of(left)),
            (upright.to_owned(), vertical),
        ];
    }
    let Some(&head) = model.bones.get("head") else {
        return Vec::new();
    };
    let head = head_turn(rest, pose, head);
    // Each eye turns further outwards than inwards, or the other way around.
    for (eye, range) in [
        ("leftEye", if left > 0.0 { look.outer } else { look.inner }),
        ("rightEye", if left > 0.0 { look.inner } else { look.outer }),
    ] {
        let Some(&eye) = model.bones.get(eye) else {
            continue;
        };
        let turn = Quat::from_euler(
            EulerRot::YXZ,
            range.of(left).copysign(left).to_radians(),
            vertical.copysign(down).to_radians(),
            0.0,
        );
        pose.lean(eye, head * turn * head.inverse());
    }
    pose.update(model);
    Vec::new()
}
