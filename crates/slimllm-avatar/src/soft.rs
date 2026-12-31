//! Chest, seat and belly: they give a little as the body moves and then settle, and go along
//! with the breath, the arms and the legs. The toes move a little too.

use glam::{Mat4, Quat, Vec3};

use crate::extras::{Flesh, SoftBone};
use crate::legs;
use crate::living::wander;
use crate::model::Model;
use crate::pose::Pose;

/// Always steps of the same length.
const STEP: f32 = 1.0 / 120.0;
/// The leg the lengths below are for, in metres.
const LEG: f32 = 0.85;
/// Lagging further than this many of its lengths behind is a jump of the whole character.
const JUMP: f32 = 4.0;

struct Kind {
    /// From the bone to the middle of what it carries, in metres.
    long: f32,
    /// Swings for each second.
    beat: f32,
    /// 0 swings for ever, 1 settles at once.
    settles: f32,
    /// Never gives further than this, in degrees.
    widest: f32,
    /// How much of the lag shows: more than 1, or a walk is not seen.
    shows: f32,
}

fn kind(flesh: Flesh) -> Kind {
    let (long, beat, settles, widest, shows) = match flesh {
        Flesh::Chest => (0.09, 2.7, 0.24, 9.5, 1.7),
        // About twice the chest: slower, further and longer, or it is not seen.
        Flesh::Seat => (0.10, 2.2, 0.18, 18.0, 2.4),
        Flesh::Belly => (0.10, 3.2, 0.33, 4.0, 1.0),
    };
    Kind {
        long,
        beat,
        settles,
        widest,
        shows,
    }
}

/// What the soft parts go by at this moment.
pub struct Moment {
    pub seconds: f32,
    /// Where the whole character stands: jumping and walking are felt.
    pub stands: Mat4,
    /// How far the breath is in, from 0 to 1.
    pub air: f32,
    /// On which leg it stands, from -1 (right) to 1.
    pub weight: f32,
    pub clock: f32,
    /// Whether they swing, and whether the body moves about by itself.
    pub swings: bool,
    pub sways: bool,
}

/// Where each soft bone's end is in the room, and how fast it goes.
#[derive(Clone, Debug, Default)]
pub struct Soft {
    ends: Vec<[Vec3; 2]>,
    /// Time not yet stepped through.
    left: f32,
}

fn rotation(matrix: Mat4) -> Quat {
    matrix.to_scale_rotation_translation().1
}

/// How `to` is raised or swung by the limb from `root` to `end`, seen from the body part `body`.
fn limb(model: &Model, pose: &Pose, [body, root, end]: [&str; 3]) -> Option<(Vec3, Quat)> {
    let node = |name: &str| model.bones.get(name).copied();
    let (body, root, end) = (node(body)?, node(root)?, node(end)?);
    let line = (pose.position(end) - pose.position(root)).try_normalize()?;
    let turn = rotation(pose.world[body]);
    Some((turn.inverse() * line, turn))
}

/// What a soft bone does on purpose, in the room.
fn flexed(model: &Model, pose: &Pose, bone: &SoftBone, at: &Moment) -> Quat {
    let side = if bone.side > 0.0 { "left" } else { "right" };
    match bone.flesh {
        Flesh::Chest => {
            // It lifts with the breath, and with an arm that goes above the shoulder.
            let arm = [
                "chest".to_owned(),
                format!("{side}UpperArm"),
                format!("{side}LowerArm"),
            ];
            let arm = limb(model, pose, [&arm[0], &arm[1], &arm[2]]);
            let raised = arm.map_or(0.0, |(line, _)| line.y.clamp(-1.0, 1.0).asin().max(0.0));
            Quat::from_rotation_x(-(1.5 * at.air + 0.08 * raised.to_degrees()).to_radians())
        }
        Flesh::Seat => {
            // The one over the standing leg is tense; both go along with their thigh.
            let leg = [format!("{side}UpperLeg"), format!("{side}LowerLeg")];
            let leg = limb(model, pose, ["hips", &leg[0], &leg[1]]);
            let ahead = leg.map_or(0.0, |(line, _)| line.z.atan2(-line.y).to_degrees());
            let follow = (-0.12 * ahead).clamp(-9.0, 9.0);
            let tense = 2.5 * (at.weight * bone.side).max(0.0);
            Quat::from_rotation_x((follow + tense).to_radians())
        }
        Flesh::Belly => Quat::IDENTITY,
    }
}

impl Soft {
    /// Moves on; `pose` must be updated, and is again afterwards.
    pub fn step(&mut self, model: &Model, pose: &mut Pose, at: &Moment) {
        let extras = &model.extras;
        if extras.soft.is_empty() && extras.toes.is_empty() {
            return;
        }
        let size = legs::length(model, pose).map_or(1.0, |long| long / LEG);
        self.left = (self.left + at.seconds).min(0.1);
        let steps = (self.left / STEP) as usize;
        self.left -= steps as f32 * STEP;
        let fresh = self.ends.len() != extras.soft.len();
        if fresh {
            self.ends = vec![[Vec3::ZERO; 2]; extras.soft.len()];
        }
        let body = rotation(at.stands);
        for (bone, end) in extras.soft.iter().zip(&mut self.ends) {
            let kind = kind(bone.flesh);
            let long = kind.long * size;
            let way = rotation(pose.world[bone.node]) * bone.out;
            let target = at
                .stands
                .transform_point3(pose.position(bone.node) + way * long);
            if fresh || !at.swings || end[0].distance(target) > JUMP * long {
                *end = [target, Vec3::ZERO];
            }
            let pull = (std::f32::consts::TAU * kind.beat).powi(2);
            let drag = 2.0 * kind.settles * pull.sqrt();
            for _ in 0..steps {
                let [place, speed] = *end;
                let speed = speed + ((target - place) * pull - speed * drag) * STEP;
                *end = [place + speed * STEP, speed];
            }
            let behind = body.inverse() * (end[0] - target);
            let lag = Quat::from_rotation_arc(way, (way * long + behind).normalize_or(way));
            let (axis, angle) = lag.to_axis_angle();
            let lag =
                Quat::from_axis_angle(axis, (angle * kind.shows).min(kind.widest.to_radians()));
            pose.lean(bone.node, lag * flexed(model, pose, bone, at));
        }
        if at.sways {
            for (i, &(node, _)) in extras.toes.iter().enumerate() {
                let own = i as f32 * 3.7;
                let by = 4.0 * (wander(at.clock + own, 6.3) - wander(own, 6.3));
                pose.lean(node, Quat::from_rotation_x(by.to_radians()));
            }
        }
        pose.update(model);
    }
}
