//! How a character stands when it does nothing: arms hanging loosely, hands half open. All
//! of it is worked out in the room's directions, so it suits every file.

use glam::{Quat, Vec3};

use crate::gesture::Style;
use crate::model::Model;
use crate::pose::Pose;

/// How one arm hangs, in degrees. Nobody holds both arms the same.
struct Arm {
    side: &'static str,
    /// Away from the body, and forward, seen from straight down.
    upper: [f32; 2],
    fore: [f32; 2],
    /// The hand against the forearm: towards the palm, towards the little finger.
    wrist: [f32; 2],
    /// The back of the hand comes to the front; half of it already in the forearm.
    twist: f32,
    /// How much more or less the fingers curl than in [`CURLS`].
    curl: f32,
}

const ARMS: [Arm; 2] = [
    Arm {
        side: "left",
        upper: [15.0, -5.0],
        fore: [5.0, 19.0],
        wrist: [9.0, 4.0],
        twist: 24.0,
        curl: 1.0,
    },
    Arm {
        side: "right",
        upper: [17.0, -2.0],
        fore: [3.0, 25.0],
        wrist: [13.0, 6.0],
        twist: 32.0,
        curl: 1.22,
    },
];

/// Softer: the elbows at the waist, the forearms a little to the front, light hands.
const LADY: [Arm; 2] = [
    Arm {
        side: "left",
        upper: [5.0, -9.0],
        fore: [3.0, 30.0],
        wrist: [16.0, -4.0],
        twist: 6.0,
        curl: 0.7,
    },
    Arm {
        side: "right",
        upper: [6.0, -6.0],
        fore: [1.0, 21.0],
        wrist: [12.0, -6.0],
        twist: 10.0,
        curl: 0.8,
    },
];
/// Her legs, in degrees forward and to the middle: close together, one knee before the other.
const LEGS: [(&str, [f32; 2]); 4] = [
    ("leftUpperLeg", [-9.0, 3.2]),
    ("leftLowerLeg", [13.0, 0.0]),
    ("leftFoot", [-4.0, -3.2]),
    ("rightUpperLeg", [0.0, 1.6]),
];

/// Degrees that each finger's three bones bend towards the palm; more to the little finger.
/// Last: how far it closes up to the middle finger.
pub const CURLS: [(&str, [f32; 3], f32); 4] = [
    ("Index", [10.0, 22.0, 14.0], 4.0),
    ("Middle", [14.0, 28.0, 17.0], 0.0),
    ("Ring", [18.0, 32.0, 19.0], -4.0),
    ("Little", [21.0, 35.0, 20.0], -9.0),
];

fn turn(axis: Vec3, degrees: f32) -> Quat {
    axis.try_normalize().map_or(Quat::IDENTITY, |axis| {
        Quat::from_axis_angle(axis, degrees.to_radians())
    })
}

/// An arm opens at most this much further to stay out of wide clothes.
const WIDEST: u8 = 30;

/// Lets the arms and hands of a pose with its arms straight out hang down, beside what the
/// character wears and not in it.
pub fn relax(pose: &mut Pose, model: &Model, style: Style) {
    if style == Style::Female {
        for (bone, [ahead, inwards]) in LEGS {
            let Some(&node) = model.bones.get(bone) else {
                continue;
            };
            // The left leg is at +x.
            let side = if bone.starts_with("left") { -1.0 } else { 1.0 };
            let by = turn(Vec3::X, ahead) * turn(Vec3::Z, inwards * side);
            pose.turn(model, node, by);
        }
    }
    let straight = pose.clone();
    let arms = match style {
        Style::Male => &ARMS,
        Style::Female => &LADY,
    };
    for arm in arms {
        let clothes = Clothes::beside(&straight, model, arm.side);
        for open in 0..=WIDEST {
            let mut next = pose.clone();
            hang(&mut next, model, arm, f32::from(open));
            if open == WIDEST || !clothes.touch(&next, model, arm.side) {
                *pose = next;
                break;
            }
        }
    }
}

fn hang(pose: &mut Pose, model: &Model, arm: &Arm, open: f32) {
    let bone = |name: &str| model.bones.get(&format!("{}{name}", arm.side)).copied();
    let (Some(upper), Some(lower)) = (bone("UpperArm"), bone("LowerArm")) else {
        return;
    };
    let along = pose.position(lower) - pose.position(upper);
    let Some(out) = Vec3::new(along.x, 0.0, along.z).try_normalize() else {
        return;
    };
    // Forward for the character is +Z once it faces the viewer.
    let towards = |[away, forward]: [f32; 2]| {
        let [away, forward] = [away, forward].map(|angle| angle.to_radians().tan());
        (out * away + Vec3::Z * forward - Vec3::Y).normalize()
    };
    let ([upper_away, back], [away, forward]) = (arm.upper, arm.fore);
    // Mostly from the elbow: the shoulder would lift the whole sleeve.
    let hanging = towards([upper_away + open * 0.4, back]);
    let bent = towards([away + open, forward]);
    pose.turn(
        model,
        upper,
        Quat::from_rotation_arc(along.normalize(), hanging),
    );
    let Some(hand) = bone("Hand") else {
        pose.turn(model, lower, Quat::from_rotation_arc(hanging, bent));
        return;
    };
    let along = pose.position(hand) - pose.position(lower);
    let along = along.normalize_or(hanging);
    // Turning in is the other way round on the other side.
    let inward = if out.x < 0.0 { arm.twist } else { -arm.twist };
    let half = turn(bent, inward * 0.5);
    pose.turn(model, lower, half * Quat::from_rotation_arc(along, bent));
    pose.turn(model, hand, half);
    let Some(palm) = Palm::find(pose, &bone, hand, out.x) else {
        return;
    };
    let [bend, down] = arm.wrist;
    pose.turn(
        model,
        hand,
        turn(palm.closing(), bend) * turn(palm.facing, down * palm.side),
    );
    let Some(palm) = Palm::find(pose, &bone, hand, out.x) else {
        return;
    };
    for (finger, bends, close) in CURLS {
        let joints = ["Proximal", "Intermediate", "Distal"].map(|j| bone(&format!("{finger}{j}")));
        let axis = hinge(pose, &bone, finger, &palm);
        for (at, (joint, bend)) in joints.into_iter().zip(bends).enumerate() {
            let Some(joint) = joint else { continue };
            let close = if at == 0 { close * palm.side } else { 0.0 };
            let by = turn(axis, bend * arm.curl) * turn(palm.facing, close);
            pose.turn(model, joint, by);
        }
    }
    // The thumb lies beside the index finger, its tip a little bent.
    for (joint, across, bend) in [
        ("ThumbMetacarpal", 16.0, 6.0),
        ("ThumbProximal", 12.0, 8.0),
        ("ThumbDistal", 6.0, 12.0),
    ] {
        if let Some(joint) = bone(joint) {
            let by = turn(palm.facing, across * palm.side) * turn(palm.closing(), bend * arm.curl);
            pose.turn(model, joint, by);
        }
    }
}

/// Around what one finger closes: square to the finger itself and to the palm, so that it curls
/// straight into it. One line for all four bends the outer fingers sideways.
pub fn hinge(
    pose: &Pose,
    bone: &impl Fn(&str) -> Option<usize>,
    finger: &str,
    palm: &Palm,
) -> Vec3 {
    let at = |joint: &str| bone(&format!("{finger}{joint}")).map(|node| pose.position(node));
    let tip = at("Distal").or_else(|| at("Intermediate"));
    let along = at("Proximal").zip(tip).map(|(root, tip)| tip - root);
    let own = along.and_then(|along| along.cross(palm.facing).try_normalize());
    own.unwrap_or_else(|| palm.closing().normalize_or(Vec3::X))
}

/// The finger bones of both hands, the left one first, and around what they close in `pose`;
/// only for hands that have them all.
pub fn fingers(model: &Model, pose: &Pose) -> Vec<(usize, Vec3)> {
    let mut found = Vec::new();
    for (side, out) in [("left", 1.0), ("right", -1.0)] {
        let bone = |name: &str| model.bones.get(&format!("{side}{name}")).copied();
        let palm = bone("Hand").and_then(|hand| Palm::find(pose, &bone, hand, out));
        let Some(palm) = palm else {
            return Vec::new();
        };
        for (finger, ..) in CURLS {
            let axis = hinge(pose, &bone, finger, &palm);
            for joint in ["Proximal", "Intermediate", "Distal"] {
                let Some(node) = bone(&format!("{finger}{joint}")) else {
                    return Vec::new();
                };
                found.push((node, axis));
            }
        }
    }
    found
}

/// Which way a hand points now, in the room.
pub struct Palm {
    /// From the wrist to the middle finger.
    pub along: Vec3,
    /// Out of the palm.
    pub facing: Vec3,
    /// 1 or -1: turning by it around `facing` goes from the index to the little finger.
    pub side: f32,
}

impl Palm {
    pub fn find(
        pose: &Pose,
        bone: &impl Fn(&str) -> Option<usize>,
        hand: usize,
        out: f32,
    ) -> Option<Self> {
        let at = |name: &str| bone(name).map(|node| pose.position(node));
        let along = at("MiddleProximal")? - pose.position(hand);
        let across = at("LittleProximal")? - at("IndexProximal")?;
        let facing = across.cross(along).try_normalize()?;
        let left = if out < 0.0 { -1.0 } else { 1.0 };
        Some(Self {
            along: along.try_normalize()?,
            facing: facing * left,
            side: -left,
        })
    }

    /// Turning around this closes the hand.
    pub fn closing(&self) -> Vec3 {
        self.along.cross(self.facing)
    }
}

/// Every point of the body and clothes that does not go along with the arms.
pub fn without_arms(pose: &Pose, model: &Model) -> Vec<Vec3> {
    let arms = ["leftUpperArm", "rightUpperArm"];
    let arms = arms.iter().filter_map(|name| model.bones.get(*name));
    let arms: Vec<usize> = arms.copied().collect();
    points(pose, model, &below(model, &arms, None), |held| held < 0.3)
}

/// Every point that goes along with this bone, or with those it carries down to `end`.
pub fn points_of(pose: &Pose, model: &Model, node: usize, end: Option<usize>) -> Vec<Vec3> {
    points(pose, model, &below(model, &[node], end), |held| held > 0.6)
}

/// For each node whether it is one of these or carried by them; `end` and what it carries is not.
fn below(model: &Model, these: &[usize], end: Option<usize>) -> Vec<bool> {
    let mut below = vec![false; model.nodes.len()];
    for &node in &model.order {
        let carried = model.nodes[node].parent.is_some_and(|parent| below[parent]);
        below[node] = (carried || these.contains(&node)) && end != Some(node);
    }
    below
}

/// Where the points are for which `keep` says yes to how much `these` nodes hold them.
fn points(pose: &Pose, model: &Model, these: &[bool], keep: impl Fn(f32) -> bool) -> Vec<Vec3> {
    let mut points = Vec::new();
    for part in model.parts.iter().filter(|part| !part.prop) {
        let joints: Vec<_> = pose.joints(model, part).collect();
        let skin = part.skin.and_then(|skin| model.skins.get(skin));
        for (i, point) in part.positions.iter().enumerate() {
            let (mut at, mut held) = (Vec3::ZERO, 0.0);
            for (joint, weight) in part.joints[i].iter().zip(part.weights[i]) {
                let joint = usize::from(*joint);
                if weight > 0.0 {
                    at += weight * joints[joint].transform_point3(*point);
                    let node = skin.map_or(part.node, |skin| skin.joints[joint]);
                    held += if these[node] { weight } else { 0.0 };
                }
            }
            if keep(held) {
                points.push(at);
            }
        }
    }
    points
}

/// The body and clothes on one side, without the arms.
struct Clothes {
    /// To this side.
    out: f32,
    points: Vec<Vec3>,
}

impl Clothes {
    fn beside(pose: &Pose, model: &Model, side: &str) -> Self {
        let shoulder = model.bones.get(&format!("{side}UpperArm"));
        let out = shoulder.map_or(1.0, |&node| pose.position(node).x.signum());
        let mut points = without_arms(pose, model);
        points.retain(|at| at.x * out > 0.0);
        Self { out, points }
    }

    /// Whether the forearm or the hand is in them, or on their inner side.
    fn touch(&self, pose: &Pose, model: &Model, side: &str) -> bool {
        let at = |name: &str| {
            let node = model.bones.get(&format!("{side}{name}"))?;
            Some(pose.position(*node))
        };
        let (Some(elbow), Some(hand)) = (at("LowerArm"), at("Hand")) else {
            return false;
        };
        let long = elbow.distance(hand);
        let mut places: Vec<(Vec3, f32)> = [0.25, 0.5, 0.75, 1.0]
            .map(|part| (elbow.lerp(hand, part), long * (0.18 - 0.08 * part)))
            .into();
        for (finger, ..) in CURLS {
            let joints = ["Proximal", "Intermediate", "Distal"];
            let joints = joints.map(|joint| at(&format!("{finger}{joint}")));
            places.extend(joints.into_iter().flatten().map(|at| (at, long * 0.05)));
        }
        places.iter().any(|(place, thick)| {
            self.points.iter().any(|point| {
                (point.y - place.y).abs() < *thick
                    && (point.z - place.z).abs() < *thick
                    && point.x * self.out > place.x * self.out - thick
            })
        })
    }
}
