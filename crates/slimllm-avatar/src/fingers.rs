//! How the fingers of a hand lie: a fist, a flat palm, half a heart.

use std::collections::BTreeMap;

use glam::{Quat, Vec3};
use serde::Deserialize;

use crate::model::Model;
use crate::order::{bone, quat};
use crate::pose::Pose;
use crate::stance::{self, Palm};

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Thumb {
    #[default]
    Beside,
    Over,
    Up,
    /// In line with a flat palm.
    Flat,
    /// Away from the palm, to where that looks: the lower half of a heart.
    Heart,
}

/// Degrees of the bones of a finger that is closed, and of the three thumbs.
const FIST: [(&str, f32); 3] = [
    ("Proximal", 85.0),
    ("Intermediate", 100.0),
    ("Distal", 60.0),
];
const FINGERS: [&str; 4] = ["Index", "Middle", "Ring", "Little"];
const THUMBS: [(Thumb, [[f32; 3]; 3]); 5] = [
    (
        Thumb::Beside,
        [[10.0, 0.0, 5.0], [0.0, -8.0, 0.0], [0.0, -8.0, 0.0]],
    ),
    (
        Thumb::Over,
        [[35.0, -15.0, 10.0], [0.0, -35.0, 10.0], [0.0, -45.0, 0.0]],
    ),
    (
        Thumb::Up,
        [[-15.0, 30.0, 0.0], [0.0, 15.0, 0.0], [0.0, 10.0, 0.0]],
    ),
    (
        Thumb::Flat,
        [[-14.0, 8.0, 0.0], [0.0, 4.0, 0.0], [0.0, 2.0, 0.0]],
    ),
    (
        Thumb::Heart,
        [[0.0, 0.0, 70.0], [0.0, 0.0, -7.0], [0.0, 0.0, -7.0]],
    ),
];

/// A written motion bends its fingers about one fixed axis, right for a hand that lies flat
/// and straight along the arm. Here the same degrees bend each finger on this hand's own hinge.
pub(crate) fn own_hinges(
    model: &Model,
    written: &BTreeMap<String, [f32; 3]>,
    turns: &mut [(String, Quat)],
) {
    let rest = Pose::rest(model);
    for (side, out) in [("left", 1.0_f32), ("right", -1.0)] {
        let own = |name: &str| model.bones.get(&format!("{side}{name}")).copied();
        let Some(palm) = own("Hand").and_then(|hand| Palm::find(&rest, &own, hand, out)) else {
            continue;
        };
        for finger in FINGERS {
            let hinge = stance::hinge(&rest, &own, finger, &palm);
            for (joint, _) in FIST {
                let name = format!("{side}{finger}{joint}");
                let turn = turns.iter_mut().find(|(known, _)| *known == name);
                if let (Some(&[x, y, z]), Some((_, turn))) = (written.get(&name), turn) {
                    let bend = Quat::from_axis_angle(hinge, (-out * z).to_radians());
                    *turn = quat([x, y, 0.0]) * bend;
                }
            }
        }
    }
}

/// The turns of the fingers.
pub fn fingers(
    model: &Model,
    (side, out): (&str, f32),
    (curl, spread, thumb): ([f32; 4], f32, Thumb),
) -> Vec<(String, Quat)> {
    let mut turns = Vec::new();
    let rest = Pose::rest(model);
    let own = |name: &str| model.bones.get(&format!("{side}{name}")).copied();
    let palm = own("Hand").and_then(|hand| Palm::find(&rest, &own, hand, out));
    for (at, finger) in FINGERS.iter().enumerate() {
        // Without a palm: as for fingers that point straight along the arm.
        let hinge = palm.as_ref().map_or(Vec3::Z * -out, |palm| {
            stance::hinge(&rest, &own, finger, palm)
        });
        for (joint, bend) in FIST {
            let apart = if joint == "Proximal" {
                spread * (1.0 - at as f32)
            } else {
                0.0
            };
            let name = format!("{side}{finger}{joint}");
            if bone(model, &name).is_some() {
                let apart = Quat::from_rotation_y((-out * apart).to_radians());
                let bend = Quat::from_axis_angle(hinge, (bend * curl[at]).to_radians());
                turns.push((name, apart * bend));
            }
        }
    }
    let thumb = THUMBS.iter().find(|(known, _)| *known == thumb);
    let joints = ["Metacarpal", "Proximal", "Distal"];
    for (joint, [x, y, z]) in joints.iter().zip(thumb.into_iter().flat_map(|t| t.1)) {
        let name = format!("{side}Thumb{joint}");
        if bone(model, &name).is_some() {
            // Written for the right hand.
            turns.push((name, quat([x, -out * y, -out * z])));
        }
    }
    turns
}
