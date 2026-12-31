//! Bones beyond the standard VRM ones, found by their names (see `docs/AVATAR_MODELS.md`): a
//! character that has them gets the movement, one without them is as before.

use glam::{Quat, Vec3};

use crate::model::{Model, Node, Transform};
use crate::pose::Pose;
use crate::reach::around;

/// Twist bones: their name, the bone whose turning around itself they share, the bone at the far
/// end of that one, and how much of it. Below zero they hold back what their parent turns, so
/// that the skin at the shoulder and hip is not wrung.
const TWISTS: [(&str, &str, &str, f32); 3] = [
    ("LowerArmTwist", "Hand", "LowerArm", 0.5),
    ("UpperArmTwist", "UpperArm", "LowerArm", -0.6),
    ("UpperLegTwist", "UpperLeg", "LowerLeg", -0.5),
];

/// Which part of the body a soft bone is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flesh {
    Chest,
    Seat,
    Belly,
}

const SOFT: [(&str, Flesh, f32); 5] = [
    ("leftPectoral", Flesh::Chest, 1.0),
    ("rightPectoral", Flesh::Chest, -1.0),
    ("leftGlute", Flesh::Seat, 1.0),
    ("rightGlute", Flesh::Seat, -1.0),
    ("belly", Flesh::Belly, 0.0),
];

const TOES: [&str; 5] = ["ToeBig_1", "Toe2_1", "Toe3_1", "Toe4_1", "Toe5_1"];

/// How much of the arm's lift the collarbone takes, lifting and hanging, and the most of each in
/// radians. Without it a hanging arm leaves square shoulder pads and a raised one wrings the skin.
const COLLAR_UP: (f32, f32) = (0.4, 0.52);
/// Hanging, it is wholly down once the arm is this far below level, so that every pose with a
/// hanging arm has its shoulder in the same place and hands land where they are aimed.
const COLLAR_DOWN: (f32, f32) = (0.7, 0.17);

/// A collarbone that follows its arm. It changes where the bones are placed, never what they are
/// turned by, so whoever poses the shoulder or the arm still says where the arm points.
#[derive(Clone, Copy, Debug)]
pub struct Collar {
    shoulder: usize,
    upper: usize,
    /// The arm's line as the upper arm sees it, and up as the shoulder's parent sees it.
    line: Vec3,
    up: Vec3,
    /// How high the arm stands at rest.
    level: f32,
}

impl Collar {
    /// The lifting turn in the parent's frame, for these turns of shoulder and upper arm.
    fn lift(&self, shoulder: Quat, upper: Quat) -> Quat {
        let line = shoulder * upper * self.line;
        let lifted = line.dot(self.up).clamp(-1.0, 1.0).asin() - self.level;
        let by = if lifted > 0.0 {
            let (share, most) = COLLAR_UP;
            (lifted * share * (lifted / (lifted + 0.2))).min(most)
        } else {
            let (full, most) = COLLAR_DOWN;
            let ease = |part: f32| {
                let part = part.clamp(0.0, 1.0);
                part * part * (3.0 - 2.0 * part)
            };
            -most * ease(-lifted / full)
        };
        let axis = line.cross(self.up).normalize_or_zero();
        if axis == Vec3::ZERO {
            return Quat::IDENTITY;
        }
        Quat::from_axis_angle(axis, by)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Twist {
    pub node: usize,
    source: usize,
    /// Its turn at rest, and the source's.
    rest: Quat,
    source_rest: Quat,
    /// The line it turns around, as the source and as this bone see it.
    from: Vec3,
    to: Vec3,
    share: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SoftBone {
    pub node: usize,
    pub flesh: Flesh,
    /// 1 on its left, -1 on its right, 0 in the middle.
    pub side: f32,
    /// Where it sticks out to, as the bone sees it.
    pub out: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct Extras {
    pub collars: Vec<Collar>,
    pub twists: Vec<Twist>,
    pub soft: Vec<SoftBone>,
    /// Single toes, with their side.
    pub toes: Vec<(usize, f32)>,
}

fn named(nodes: &[Node], name: &str) -> Option<usize> {
    nodes
        .iter()
        .position(|node| node.name.eq_ignore_ascii_case(name))
}

impl Extras {
    /// What `model` has of them. A bone the file itself moves with a rule is left to that rule.
    pub fn find(model: &Model) -> Self {
        let rest = Pose::rest(model);
        let turn = |node: usize| rest.world[node].to_scale_rotation_translation().1;
        let free = |node: &usize| !model.constraints.iter().any(|rule| rule.node == *node);
        let own = |name: &str| named(&model.nodes, name).filter(free);
        let mut found = Self::default();
        for side in ["left", "right"] {
            let bone = |name: &str| model.bones.get(&format!("{side}{name}")).copied();
            let arm = (bone("Shoulder"), bone("UpperArm"), bone("LowerArm"));
            if let (Some(shoulder), Some(upper), Some(lower)) = arm
                && model.nodes[upper].parent == Some(shoulder)
                && free(&shoulder)
                && free(&upper)
            {
                let line = (rest.position(lower) - rest.position(upper)).normalize_or(Vec3::X);
                let parent = model.nodes[shoulder].parent.map_or(Quat::IDENTITY, turn);
                found.collars.push(Collar {
                    shoulder,
                    upper,
                    line: turn(upper).inverse() * line,
                    up: parent.inverse() * Vec3::Y,
                    level: line.y.clamp(-1.0, 1.0).asin(),
                });
            }
            for (name, source, end, share) in TWISTS {
                let start = if source == "Hand" { end } else { source };
                let end = if source == "Hand" { source } else { end };
                let (Some(node), Some(source), Some(start), Some(end)) = (
                    own(&format!("{side}{name}")),
                    bone(source),
                    bone(start),
                    bone(end),
                ) else {
                    continue;
                };
                let line = (rest.position(end) - rest.position(start)).normalize_or(Vec3::X);
                found.twists.push(Twist {
                    node,
                    source,
                    rest: model.nodes[node].rest.rotation,
                    source_rest: model.nodes[source].rest.rotation,
                    from: turn(source).inverse() * line,
                    to: turn(node).inverse() * line,
                    share,
                });
            }
            let side_of = if side == "left" { 1.0 } else { -1.0 };
            let toes = TOES.iter().filter_map(|toe| own(&format!("{side}{toe}")));
            found.toes.extend(toes.map(|node| (node, side_of)));
        }
        for (name, flesh, side) in SOFT {
            let Some(node) = own(name) else { continue };
            // The seat sticks out to the back, the rest to the front.
            let out = if flesh == Flesh::Seat {
                Vec3::NEG_Z
            } else {
                Vec3::Z
            };
            found.soft.push(SoftBone {
                node,
                flesh,
                side,
                out: turn(node).inverse() * out,
            });
        }
        found
    }

    /// `at`'s transform as it is placed: a collarbone lifted by its arm, and that arm turned back
    /// by as much.
    #[must_use]
    pub fn collared(&self, local: &[Transform], at: usize) -> Transform {
        let mut placed = local[at];
        for collar in &self.collars {
            if at != collar.shoulder && at != collar.upper {
                continue;
            }
            let (shoulder, upper) = (
                local[collar.shoulder].rotation,
                local[collar.upper].rotation,
            );
            let lift = collar.lift(shoulder, upper);
            placed.rotation = if at == collar.shoulder {
                lift * shoulder
            } else {
                (lift * shoulder).inverse() * shoulder * upper
            }
            .normalize();
        }
        placed
    }

    /// Turns the twist bones by what their sources have turned; false when there are none.
    pub fn follow(&self, local: &mut [crate::model::Transform]) -> bool {
        for twist in &self.twists {
            let turned = twist.source_rest.inverse() * local[twist.source].rotation;
            let angle = around(turned.normalize(), twist.from);
            let by = Quat::from_axis_angle(twist.to, angle * twist.share);
            local[twist.node].rotation = (twist.rest * by).normalize();
        }
        !self.twists.is_empty()
    }
}
