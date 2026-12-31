//! One arm with its hand and fingers: brings it to where a gesture wants it.

use glam::{Quat, Vec3};

use crate::gesture::{Arm, palm};
use crate::model::Model;
use crate::playing::way;
use crate::pose::Pose;
use crate::stance::{self, Palm};

/// A joint of a finger. `open` and `shut` turn it straight and into a fist, in the directions of
/// the hand at ease.
#[derive(Clone, Copy, Debug)]
struct Joint {
    node: usize,
    /// Which of the four numbers for the fingers it listens to.
    finger: usize,
    open: Vec3,
    shut: Vec3,
}

/// How a hand was turned at the last step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turned {
    /// The forearm around itself, in radians.
    twist: f32,
    /// What the wrist does once the arm is there.
    wrist: Quat,
}

#[derive(Clone, Debug)]
pub struct Limb {
    /// 1 for the left arm, -1 for the right one.
    pub out: f32,
    pub upper: usize,
    lower: usize,
    hand: usize,
    /// Of the upper arm and the forearm.
    pub lengths: [f32; 2],
    /// From the wrist to the knuckles, and to the last joint of the middle finger.
    pub knuckle: f32,
    pub hand_long: f32,
    /// How the hand is turned at ease, and that seen from its palm; without fingers nobody
    /// knows where the palm is.
    ease: Quat,
    palm: Option<Quat>,
    joints: Vec<Joint>,
}

fn rotation(pose: &Pose, node: usize) -> Quat {
    pose.world[node].to_scale_rotation_translation().1
}

/// The directions of an upper arm and a forearm with these lengths that bring the wrist from the
/// shoulder to `to`, the elbow towards `pole`.
pub fn bend(to: Vec3, [upper, fore]: [f32; 2], pole: Vec3) -> (Vec3, Vec3) {
    let line = to.normalize_or(Vec3::NEG_Y);
    let least = (upper - fore).abs() * 1.01 + 1e-4;
    let far = to.length().clamp(least, (upper + fore) * 0.995);
    let aside = (pole - pole.project_onto_normalized(line)).normalize_or(Vec3::Z);
    let part = (upper * upper + far * far - fore * fore) / (2.0 * upper * far);
    let part = part.clamp(-1.0, 1.0);
    let way = line * part + aside * (1.0 - part * part).sqrt();
    (way, (line * far - way * upper).normalize_or(line))
}

/// The angle by which `turn` turns around `axis`, from -180 to 180 degrees, in radians.
pub(crate) fn around(turn: Quat, axis: Vec3) -> f32 {
    let half = Vec3::new(turn.x, turn.y, turn.z).dot(axis);
    let angle = 2.0 * half.atan2(turn.w);
    let whole = std::f32::consts::TAU;
    angle - whole * (angle / whole).round()
}

impl Limb {
    pub fn find(model: &Model, rest: &Pose, side: &str, out: f32) -> Option<Self> {
        let bone = |name: &str| model.bones.get(&format!("{side}{name}")).copied();
        let [upper, lower, hand] = [bone("UpperArm")?, bone("LowerArm")?, bone("Hand")?];
        let far = |a: usize, b: usize| rest.position(a).distance(rest.position(b));
        let lengths = [far(upper, lower), far(lower, hand)];
        if lengths.iter().any(|long| *long < 1e-4) {
            return None;
        }
        let ease = rotation(rest, hand);
        let found = Palm::find(rest, &bone, hand, out);
        let joints = found.as_ref().map(|palm| joints(rest, palm, &bone));
        let to = |name: &str, or: f32| bone(name).map_or(or * lengths[1], |node| far(hand, node));
        Some(Self {
            out,
            upper,
            lower,
            hand,
            lengths,
            knuckle: to("MiddleProximal", 0.35),
            hand_long: to("MiddleDistal", 0.65),
            ease,
            palm: found.map(|found| palm(found.along, found.facing).inverse() * ease),
            joints: joints.unwrap_or_default(),
        })
    }

    /// The upper arm, the forearm and the hand.
    pub fn nodes(&self) -> [usize; 3] {
        [self.upper, self.lower, self.hand]
    }

    /// How the hand's bone is turned with its fingers pointing `along` and its palm `facing`.
    pub fn turned_to(&self, along: Vec3, facing: Vec3) -> Option<Quat> {
        self.palm.map(|from_palm| palm(along, facing) * from_palm)
    }

    pub fn long(&self) -> f32 {
        self.lengths[0] + self.lengths[1]
    }

    /// Brings the arm in `pose` to `aim`, as far as its level says. `torso`: how the upper body
    /// has turned. `turned`: the last step, and
    /// `most` how far it may turn in this one. The fingers are only leaned: `pose` needs an update.
    pub fn reach(
        &self,
        model: &Model,
        pose: &mut Pose,
        aim: &Arm,
        torso: Quat,
        (turned, most): (&mut Turned, f32),
    ) {
        let part = aim.level;
        if part < 1e-4 {
            return;
        }
        // The right arm goes further round: it is the one that comes last.
        let ahead = torso * Vec3::Z * if self.out < 0.0 { 1.3 } else { 1.0 };
        let [shoulder, elbow, wrist] =
            [self.upper, self.lower, self.hand].map(|node| pose.position(node));
        let old_upper = (elbow - shoulder).normalize_or(Vec3::NEG_Y);
        let old_fore = (wrist - elbow).normalize_or(old_upper);
        let end = [(aim.upper, old_upper), (aim.fore, old_fore)]
            .map(|(to, or)| (torso * to).normalize_or(or));

        // The elbow is a hinge: half of the turning that keeps it one is done by the shoulder.
        let swing = Quat::from_rotation_arc(old_upper, end[0]);
        let [from, hinge] = [swing * old_upper.cross(old_fore), end[0].cross(end[1])];
        let sure = (from.length().min(hinge.length()) / 0.3).min(1.0);
        let angle = end[0].dot(from.cross(hinge)).atan2(from.dot(hinge));
        let hinged = 0.5 * sure * angle;
        // How the upper arm and the forearm turn with this much of it done.
        let turns = |part: f32| {
            let upper = way(old_upper, end[0], part, ahead);
            let fore = way(old_fore, end[1], part, ahead);
            let swing = Quat::from_rotation_arc(old_upper, upper);
            let swing = Quat::from_axis_angle(upper, hinged * part) * swing;
            let bend = Quat::from_rotation_arc((swing * old_fore).normalize(), fore);
            (swing, bend, fore)
        };
        let old_hand = rotation(pose, self.hand);
        let (swing, bend, fore) = turns(part);
        pose.turn(model, self.upper, swing);
        pose.turn(model, self.lower, bend);
        if let Some(palm) = self.palm {
            // What the wrist has to do is seen from the arm at its end: on the way there it is
            // a part of that, and never the other way round.
            let (swing, bend, _) = turns(1.0);
            let end = (bend * swing * old_hand).inverse() * torso * aim.palm * palm;
            let now = rotation(pose, self.hand);
            // Near half a turn there are two ways round: it goes on the way it went.
            let end = end.normalize();
            let before = if part < 0.05 {
                Quat::IDENTITY
            } else {
                turned.wrist
            };
            let end = if end.dot(before) < 0.0 { -end } else { end };
            turned.wrist = end;
            let axis = Vec3::new(end.x, end.y, end.z);
            let angle = 2.0 * axis.length().atan2(end.w);
            let axis = axis.normalize_or(Vec3::X);
            let by = Quat::from_axis_angle(axis, angle * part);
            let by = (now * by * now.inverse()).normalize();
            // The two bones of the forearm share the turning with the wrist.
            // Changing from one gesture to another, the short way there can become the other way
            // round: the forearm then turns back and does not jump.
            let wanted = 0.5 * around(by, fore);
            turned.twist = if part < 0.05 {
                wanted
            } else {
                turned.twist + (wanted - turned.twist).clamp(-most, most)
            };
            let half = Quat::from_axis_angle(fore, turned.twist);
            pose.turn(model, self.lower, half);
            pose.turn(model, self.hand, by * half.inverse());
        }
        let turned = rotation(pose, self.hand) * self.ease.inverse();
        for joint in &self.joints {
            let curl = aim.curl[joint.finger] * part;
            let by = if curl < 0.0 { joint.open } else { joint.shut };
            pose.lean(joint.node, Quat::from_scaled_axis(turned * by * curl.abs()));
        }
    }
}

/// Degrees of a finger's three joints in a fist.
const FIST: [f32; 3] = [66.0, 88.0, 52.0];

fn joints(rest: &Pose, palm: &Palm, bone: &impl Fn(&str) -> Option<usize>) -> Vec<Joint> {
    let closing = palm.closing().normalize_or(Vec3::X);
    let mut found = Vec::new();
    for (finger, (name, bends, _)) in stance::CURLS.iter().enumerate() {
        let own = stance::hinge(rest, bone, name, palm);
        let joints = ["Proximal", "Intermediate", "Distal"]
            .iter()
            .zip(bends)
            .zip(FIST);
        for ((joint, bend), fist) in joints {
            let Some(node) = bone(&format!("{name}{joint}")) else {
                continue;
            };
            found.push(Joint {
                node,
                finger,
                open: own * -bend.to_radians(),
                shut: own * (fist - bend).to_radians(),
            });
        }
    }
    // The thumb goes along with the middle finger: beside an open hand, over a fist.
    let across = palm.facing * palm.side;
    for (name, open, over, shut) in [
        ("ThumbMetacarpal", -12.0_f32, 8.0_f32, 14.0_f32),
        ("ThumbProximal", -8.0, 14.0, 24.0),
        ("ThumbDistal", -4.0, 0.0, 30.0),
    ] {
        if let Some(node) = bone(name) {
            found.push(Joint {
                node,
                finger: 1,
                open: across * open.to_radians(),
                shut: across * over.to_radians() + closing * shut.to_radians(),
            });
        }
    }
    found
}
