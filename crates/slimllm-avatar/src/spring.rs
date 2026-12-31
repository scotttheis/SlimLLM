//! Hair and cloth: bones that hang, swing and settle, as in `VRMC_springBone` 1.0 and the old
//! `secondaryAnimation`.

use glam::{Mat4, Quat, Vec3};

use crate::living::wander;
use crate::model::Model;
use crate::pose::{Pose, facing};

/// Always steps of the same length: with changing ones hair trembles.
pub const STEP: f32 = 1.0 / 60.0;
/// More than this at once is not caught up with.
const MOST_STEPS: f32 = 6.0;
/// Long enough for everything to hang still.
const SETTLE: usize = 400;
/// The strongest the breeze gets, as a part of a bone's own weight.
const BREEZE: f32 = 0.22;
/// How often a bone is pushed out of what it hits, in one step.
const PUSHES: usize = 4;
/// Tails may lag this many of their lengths behind in one step; further is a jump.
const JUMP: f32 = 2.0;
/// Hair and cloth feel this part of the character being moved; all of it looks floppy.
const FELT: f32 = 0.7;

/// Cloth lies on the body where it was made, often further out than any collider: its end
/// swings away from there, but not further in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lies {
    /// The bone of the body that carries it; the rest is as seen from there.
    pub on: usize,
    pub at: Vec3,
    /// Away from the body, one long.
    pub out: Vec3,
}

/// One bone that swings, and the point at its end that is pulled around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub node: usize,
    /// The end, as seen from the bone.
    pub tail: Vec3,
    pub stiffness: f32,
    /// Direction times strength.
    pub gravity: Vec3,
    /// 0 swings for ever, 1 not at all.
    pub drag: f32,
    pub radius: f32,
    /// Never swings further than this from where it would hang, in radians.
    pub widest: f32,
    /// Moving along with this bone is not felt.
    pub center: Option<usize>,
    /// A place in [`Springs::groups`].
    pub hits: usize,
    /// Swings only while this outfit is worn; `None` is the character's own.
    pub outfit: Option<usize>,
    pub lies: Option<Lies>,
}

/// A ball, or a rounded rod from `from` to `to`, that nothing swings through.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Collider {
    pub node: usize,
    pub from: Vec3,
    pub to: Vec3,
    pub radius: f32,
}

/// What the file says about hair and cloth.
#[derive(Debug, Default)]
pub struct Springs {
    pub joints: Vec<Joint>,
    pub colliders: Vec<Collider>,
    /// Which colliders count, for each chain.
    pub groups: Vec<Vec<usize>>,
    /// The colliders of the file's first group, for the cloth of outfits.
    pub body: Vec<usize>,
}

/// How the character as a whole was moved: along the room, and turned around its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Travel {
    pub along: Vec3,
    /// Radians to its left.
    pub turn: f32,
}

/// Where everything that swings is now.
#[derive(Clone, Debug, Default)]
pub struct Swing {
    /// For each joint, the end of its bone now and one step ago.
    tails: Vec<[Vec3; 2]>,
    /// For each joint, its center's place at the last step.
    centers: Vec<Mat4>,
    clock: f32,
    /// Time not yet stepped through.
    left: f32,
    /// The outfit that is on.
    worn: Option<usize>,
}

/// A slow, light wind that comes and goes. Neighbours get it one after the other.
fn breeze(clock: f32, at: Vec3) -> Vec3 {
    let clock = clock + at.x * 3.0 + at.z * 1.5 - at.y * 1.2;
    let gust = 0.55 + 0.45 * wander(clock, 17.0);
    Vec3::new(wander(clock, 5.3), 0.0, wander(clock + 40.0, 4.1)) * gust
}

impl Collider {
    /// Its ends and radius in the room.
    fn placed(&self, world: &Mat4) -> (Vec3, Vec3, f32) {
        let size = world.determinant().abs().cbrt();
        let at = |point| world.transform_point3(point);
        (at(self.from), at(self.to), self.radius * size)
    }
}

/// `point` pushed out of a rounded rod.
fn outside(point: Vec3, own: f32, (from, to, radius): (Vec3, Vec3, f32)) -> Vec3 {
    let along = to - from;
    let part = (point - from).dot(along) / along.length_squared().max(1e-12);
    let near = from + along * part.clamp(0.0, 1.0);
    let away = point - near;
    let least = radius + own;
    if away.length_squared() >= least * least {
        return point;
    }
    near + away.normalize_or(Vec3::Z) * least
}

/// `way`, but no further from `middle` than `widest`; both are one long.
fn within(way: Vec3, middle: Vec3, widest: f32) -> Vec3 {
    let off = way.angle_between(middle);
    if off <= widest {
        return way;
    }
    let axis = middle.cross(way).try_normalize();
    axis.map_or(middle, |axis| Quat::from_axis_angle(axis, widest) * middle)
}

impl Swing {
    /// Hanging still from `pose`, whose hair and cloth are placed too.
    pub fn settled(model: &Model, pose: &mut Pose) -> Self {
        let mut swing = Self::default();
        if model.springs.joints.is_empty() {
            return swing;
        }
        for _ in 0..SETTLE {
            swing.pass(model, pose, Some(Travel::default()), 0.0);
        }
        // Nothing moves any more, not even a little.
        for [now, before] in &mut swing.tails {
            *before = *now;
        }
        swing
    }

    /// Moves on by `seconds` and puts hair and cloth where they are then. `pose` has the body
    /// already; `travel` is how the character was moved meanwhile.
    pub fn step(&mut self, model: &Model, pose: &mut Pose, seconds: f32, travel: Travel) {
        if model.springs.joints.is_empty() {
            return;
        }
        if self.tails.is_empty() {
            let worn = self.worn;
            *self = Self::settled(model, pose);
            self.wear(model, worn);
        }
        self.left = (self.left + seconds).min(MOST_STEPS * STEP);
        let steps = (self.left / STEP + 1e-3).floor();
        self.left = (self.left - steps * STEP).max(0.0);
        if steps < 1.0 {
            let moved = (travel != Travel::default()).then_some(travel);
            self.shift(moved.unwrap_or_default());
            self.pass(model, pose, None, 0.0);
            return;
        }
        let each = Travel {
            along: travel.along / steps,
            turn: travel.turn / steps,
        };
        for _ in 0..steps as usize {
            self.clock += STEP;
            self.pass(model, pose, Some(each), 1.0);
        }
    }

    /// Another outfit is on: its cloth begins as it was made, and only it swings.
    pub fn wear(&mut self, model: &Model, outfit: Option<usize>) {
        if self.worn == outfit {
            return;
        }
        self.worn = outfit;
        for (tails, joint) in self.tails.iter_mut().zip(&model.springs.joints) {
            if joint.outfit.is_some() {
                // Not a place: `pass` puts it at the end of the bone.
                *tails = [Vec3::NAN; 2];
            }
        }
    }

    /// The character moved and its ends stayed behind: seen from it, they go the other way.
    fn shift(&mut self, travel: Travel) {
        let back = Quat::from_rotation_y(-travel.turn * FELT);
        for tail in self.tails.iter_mut().flatten() {
            *tail = back * (*tail - travel.along * FELT);
        }
    }

    /// Places every bone from the top down; the swinging ones after one step, or with `None`
    /// where they were.
    fn pass(&mut self, model: &Model, pose: &mut Pose, travel: Option<Travel>, wind: f32) {
        let springs = &model.springs;
        let colliders: Vec<_> = springs
            .colliders
            .iter()
            .map(|c| c.placed(&pose.world[c.node]))
            .collect();
        let fresh = self.tails.len() != springs.joints.len();
        if fresh {
            self.tails = vec![[Vec3::ZERO; 2]; springs.joints.len()];
            self.centers = vec![Mat4::IDENTITY; springs.joints.len()];
        } else if let Some(travel) = travel {
            self.shift(travel);
        }
        let top = facing(model);
        let mut next = springs.joints.iter().enumerate().peekable();
        // The joints are in the same order as the nodes.
        for &node in &model.order {
            let parent = model.nodes[node].parent.map_or(top, |p| pose.world[p]);
            let Some((at, joint)) = next.next_if(|(_, joint)| joint.node == node) else {
                pose.world[node] = parent * pose.local[node].matrix();
                continue;
            };
            let local = &mut pose.local[node];
            local.rotation = model.nodes[node].rest.rotation;
            let still = parent * local.matrix();
            if joint.outfit.is_some() && joint.outfit != self.worn {
                pose.world[node] = still;
                continue;
            }
            let from = still.w_axis.truncate();
            let wanted = still.transform_vector3(joint.tail);
            let long = wanted.length();
            let Some(wanted) = wanted.try_normalize() else {
                pose.world[node] = still;
                continue;
            };
            let center = joint.center.map(|center| pose.world[center]);
            let [now, before] = &mut self.tails[at];
            if fresh {
                [*now, *before] = [from + wanted * long; 2];
            } else if let (Some(center), Some(_)) = (center, travel) {
                let moved = center * self.centers[at].inverse();
                *now = moved.transform_point3(*now);
                *before = moved.transform_point3(*before);
            }
            self.centers[at] = center.unwrap_or_default();
            // Never far off, whatever happened: a jump is not a throw.
            if !now.is_finite() || !before.is_finite() || now.distance(from) > long * (1.0 + JUMP) {
                let by = (*now - from).try_normalize().unwrap_or(wanted);
                [*now, *before] = [from + by * long; 2];
            }
            let held = |point: Vec3| from + (point - from).normalize_or(wanted) * long;
            let mut tail = held(*now);
            if travel.is_some() {
                let weight = joint.gravity.length();
                let blown = breeze(self.clock, from) * (weight * BREEZE * wind);
                let pull = wanted * joint.stiffness + joint.gravity + blown;
                tail = held(*now + (*now - *before) * (1.0 - joint.drag) + pull * STEP);
                let hangs = (wanted * joint.stiffness + joint.gravity).normalize_or(wanted);
                tail = from + within((tail - from) / long, hangs, joint.widest) * long;
                // Keeping its length pulls it back in a little, so more than once.
                for _ in 0..PUSHES {
                    for &hit in &springs.groups[joint.hits] {
                        tail = held(outside(tail, joint.radius, colliders[hit]));
                    }
                    if let Some(lies) = joint.lies {
                        let body = &pose.world[lies.on];
                        let out = body.transform_vector3(lies.out).normalize_or_zero();
                        let off = (tail - body.transform_point3(lies.at)).dot(out);
                        if off < 0.0 {
                            tail = held(tail - out * off);
                        }
                    }
                }
                *before = *now;
                *now = tail;
            }
            let own = still.inverse().transform_vector3(tail - from);
            let turn = Quat::from_rotation_arc(
                joint.tail.normalize_or(Vec3::Y),
                own.normalize_or(Vec3::Y),
            );
            local.rotation = (local.rotation * turn).normalize();
            pose.world[node] = parent * local.matrix();
        }
    }
}
