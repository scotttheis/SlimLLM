//! Wings and tails: limbs no person has. An outfit brings the bones for them itself, hung on the
//! character's own; here they get their names, and the small movements they make by themselves.

use std::collections::BTreeSet;
use std::f32::consts::TAU;

use glam::Quat;

use crate::living::wander;
use crate::model::Model;
use crate::pose::Pose;

/// The most degrees a wing opens and closes by itself, and the most a tail bone turns.
const WING: f32 = 3.5;
const TAIL: f32 = 7.0;
/// One swing of the tail, in seconds, and how much later each bone of it follows.
const SWING: f32 = 4.6;
const LATER: f32 = 0.11;

/// The limbs an outfit can bring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limb {
    Wings,
    Tail,
}

impl Limb {
    pub const ALL: [Self; 2] = [Self::Wings, Self::Tail];

    /// How the names of its bones begin, in small or capital letters.
    fn start(self) -> &'static str {
        match self {
            Self::Wings => "wing_",
            Self::Tail => "tail_",
        }
    }

    /// The limb a bone of this name is of.
    pub(crate) fn of(bone: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|limb| {
            let start = bone.get(..limb.start().len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(limb.start()))
        })
    }

    /// The limb a ready-made motion of this name moves.
    pub(crate) fn moved_by(motion: &str) -> Option<Self> {
        if motion.starts_with("wings-") {
            Some(Self::Wings)
        } else {
            motion.starts_with("tail-").then_some(Self::Tail)
        }
    }

    /// In words, for a message.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Wings => "wings",
            Self::Tail => "tail",
        }
    }

    /// Whether the character has it now: `hidden` are the parts that are not seen.
    #[must_use]
    pub fn shows(self, model: &Model, hidden: &BTreeSet<usize>) -> bool {
        let seen: BTreeSet<usize> = (0..model.parts.len())
            .filter(|at| !hidden.contains(at))
            .filter_map(|at| model.parts[at].outfit)
            .collect();
        model.nodes.iter().any(|node| {
            Self::of(&node.name) == Some(self)
                && node.outfit.is_none_or(|outfit| seen.contains(&outfit))
        })
    }
}

/// What one bone does by itself.
#[derive(Clone, Copy, Debug)]
enum Does {
    /// Opens and closes; 1 for the left wing, -1 for the right one.
    Wing(f32),
    /// Follows the bones before it; the first is 0.
    Tail(f32),
}

/// The bones that outfits brought, with what each does.
#[derive(Clone, Debug)]
pub struct Limbs(Vec<(usize, Does)>);

impl Limbs {
    pub fn of(model: &Model) -> Self {
        let parent = |node: usize| {
            let parent = model.nodes[node].parent?;
            (Limb::of(&model.nodes[parent].name).is_some()).then_some(parent)
        };
        let does = |node: usize| {
            model.nodes[node].outfit?;
            Some(match Limb::of(&model.nodes[node].name)? {
                // The rest of a wing is carried along by its first bone.
                Limb::Wings if parent(node).is_some() => return None,
                Limb::Wings => {
                    let name = model.nodes[node].name.to_lowercase();
                    Does::Wing(if name.starts_with("wing_r") {
                        -1.0
                    } else {
                        1.0
                    })
                }
                Limb::Tail => {
                    let before = std::iter::successors(parent(node), |&node| parent(node));
                    Does::Tail(before.count() as f32)
                }
            })
        };
        let all = 0..model.nodes.len();
        Self(all.filter_map(|at| Some((at, does(at)?))).collect())
    }

    /// Turns them in `pose` as they are at this moment. `much` is how freely, from 0 to 1.
    pub fn stir(&self, pose: &mut Pose, clock: f32, air: f32, much: f32) {
        for &(node, does) in &self.0 {
            let turn = match does {
                Does::Wing(side) => {
                    // Both go back and forth, and lift a little with the breath.
                    let sweep = WING * wander(clock, 7.3) * side;
                    let lift = (1.2 * air + 0.8 * wander(clock, 9.7)) * side;
                    Quat::from_rotation_y(sweep.to_radians())
                        * Quat::from_rotation_z(lift.to_radians())
                }
                Does::Tail(before) => {
                    let at = clock / SWING - before * LATER;
                    let swing = TAIL * (at * TAU).sin() * (0.7 + 0.3 * wander(clock, 19.0));
                    Quat::from_rotation_y(swing.to_radians())
                }
            };
            pose.lean(node, Quat::IDENTITY.slerp(turn, much));
        }
    }
}
