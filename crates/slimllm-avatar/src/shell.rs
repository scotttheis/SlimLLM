//! How far the body and what it wears now reach, all around: the trunk as seen from its middle
//! line, the head from its middle. Hands and forearms stay outside of it.

use std::collections::BTreeSet;
use std::f32::consts::{PI, TAU};

use glam::{Mat4, Vec3};

use crate::look::part_name;
use crate::model::Model;
use crate::order::bone;
use crate::pose::Pose;
use crate::touch::{carried, points};

/// Squares around the trunk and the head, and up the head.
const AROUND: usize = 72;
const UP: usize = 36;
/// The height of a square of the trunk, in metres.
const HIGH: f32 = 0.015;
/// So many empty squares side by side are closed.
const GAP: usize = 3;

/// How far something reaches in each direction, square by square; round in the first number.
#[derive(Clone, Debug, PartialEq)]
struct Reach {
    rows: usize,
    far: Vec<f32>,
}

impl Reach {
    fn new(rows: usize, points: impl Iterator<Item = (f32, f32, f32)>) -> Self {
        let mut far = vec![0.0_f32; rows * AROUND];
        for (around, row, out) in points {
            if row < 0.0 || row >= rows as f32 {
                continue;
            }
            let slot = &mut far[row as usize * AROUND + around as usize % AROUND];
            *slot = slot.max(out);
        }
        let mut reach = Self { rows, far };
        for _ in 0..GAP {
            reach.spread(|own, around| {
                let known = around.iter().filter(|far| **far > 0.0);
                let (count, sum) = known.fold((0.0, 0.0), |(n, sum), far| (n + 1.0, sum + far));
                if own > 0.0 || count < 2.0 {
                    own
                } else {
                    sum / count
                }
            });
        }
        // Without its small folds; the edges stay covered.
        reach.spread(|own, around| {
            let mean = around.iter().sum::<f32>() / around.len() as f32;
            own.max(mean)
        });
        reach.spread(|own, around| {
            let mean = around.iter().sum::<f32>() / around.len() as f32;
            0.5 * (own + mean)
        });
        reach
    }

    /// Each square anew from what it was and the eight around it.
    fn spread(&mut self, new: impl Fn(f32, &[f32]) -> f32) {
        let old = self.far.clone();
        for row in 0..self.rows {
            for at in 0..AROUND {
                let mut around = [0.0; 8];
                let sides = (0..9).filter(|side| *side != 4);
                for (slot, side) in around.iter_mut().zip(sides) {
                    let row = (row + side / 3).saturating_sub(1).min(self.rows - 1);
                    let at = (at + AROUND + side % 3 - 1) % AROUND;
                    *slot = old[row * AROUND + at];
                }
                self.far[row * AROUND + at] = new(old[row * AROUND + at], &around);
            }
        }
    }

    /// Between the middles of the squares.
    fn at(&self, around: f32, row: f32) -> f32 {
        let (around, row) = (around - 0.5 + AROUND as f32, row - 0.5);
        if row <= -1.0 || row >= self.rows as f32 {
            return 0.0;
        }
        let get = |i: f32, j: f32| {
            if j < 0.0 || j >= self.rows as f32 {
                return 0.0;
            }
            self.far[j as usize * AROUND + i as usize % AROUND]
        };
        let (i, j) = (around.floor(), row.floor());
        let (x, y) = (around - i, row - j);
        let line = |j: f32| get(i, j) * (1.0 - x) + get(i + 1.0, j) * x;
        line(j) * (1.0 - y) + line(j + 1.0) * y
    }
}

fn around(x: f32, z: f32) -> f32 {
    (x.atan2(z) + PI) / TAU * AROUND as f32
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    /// Hips, chest and head, and how they are in the file's pose.
    bones: [(usize, Mat4); 3],
    /// The lowest place of the trunk, and its middle line: one place and where it goes up.
    foot: Vec3,
    line: Vec3,
    trunk: Reach,
    middle: Vec3,
    head: Reach,
}

/// Where the trunk and the head are in one pose, against the file's pose.
#[derive(Clone, Copy, Debug)]
pub struct Moved([Mat4; 3]);

impl Shell {
    /// Of the parts that are not `hidden`. Hair gives way to a hand, so it does not count.
    pub fn new(model: &Model, rest: &Pose, hidden: &BTreeSet<usize>) -> Option<Self> {
        let find = |names: &[&str]| names.iter().find_map(|name| bone(model, name));
        let hips = find(&["hips"])?;
        let chest = find(&["upperChest", "chest", "spine"])?;
        let head = find(&["head"])?;
        let knee = find(&["leftLowerLeg"]).map(|node| rest.position(node).y);

        let mut without = hidden.clone();
        without.extend((0..model.parts.len()).filter(|at| {
            let name = part_name(model, *at).to_lowercase();
            name.contains("hair")
        }));
        let arms = carried(model, &["leftUpperArm", "rightUpperArm", "head"]);
        let trunk = points(model, rest, &without, &arms, (0.3, false));
        let skull = points(
            model,
            rest,
            &without,
            &carried(model, &["head"]),
            (0.5, true),
        );

        let (low, high) = (rest.position(hips), rest.position(head));
        let floor = knee.map_or(low.y - 0.3, |knee| 0.4 * low.y + 0.6 * knee);
        let line = (high - low) / (high.y - low.y).max(0.1);
        let foot = low + line * (floor - low.y);
        let rows = ((high.y + 0.05 - floor) / HIGH).ceil().max(1.0) as usize;
        let trunk = trunk.into_iter().map(|point| {
            let off = point - foot;
            let off = off - line * off.y + Vec3::Y * off.y;
            (around(off.x, off.z), off.y / HIGH, off.x.hypot(off.z))
        });
        let trunk = Reach::new(rows, trunk);

        // The middle of the skull: above the joint of the neck, by the height of the eyes.
        let eyes = ["leftEye", "rightEye"].map(|name| bone(model, name));
        let top = skull.iter().map(|p| p.y).fold(high.y, f32::max);
        let middle = match eyes {
            [Some(left), Some(right)] => {
                let eyes = (rest.position(left) + rest.position(right)) / 2.0;
                Vec3::new(eyes.x, eyes.y, eyes.z - 0.35 * (top - high.y))
            }
            _ => high + Vec3::Y * 0.4 * (top - high.y),
        };
        let skull = skull.into_iter().map(|point| {
            let off = point - middle;
            let out = off.length();
            (around(off.x, off.z), height(off, out), out)
        });
        Some(Self {
            bones: [hips, chest, head].map(|node| (node, rest.world[node])),
            foot,
            line,
            trunk,
            middle,
            head: Reach::new(UP, skull),
        })
    }

    pub fn moved(&self, pose: &Pose) -> Moved {
        Moved(
            self.bones
                .map(|(node, was)| pose.world[node] * was.inverse()),
        )
    }

    /// How deep `point` is under what shows, in metres (less than nothing outside), and the way
    /// out.
    pub fn deep(&self, moved: &Moved, point: Vec3) -> (f32, Vec3) {
        let own = |at: usize| moved.0[at].inverse().transform_point3(point);
        // The back bends between the hips and the chest.
        let low = own(0);
        let [from, to] = [0, 1].map(|at| self.bones[at].1.w_axis.y);
        let part = ((low.y - from) / (to - from).max(0.05)).clamp(0.0, 1.0);
        let off = low.lerp(own(1), part) - self.foot;
        let off = off - self.line * off.y + Vec3::Y * off.y;
        let flat = Vec3::new(off.x, 0.0, off.z);
        let out = self.trunk.at(around(off.x, off.z), off.y / HIGH);
        let trunk = (out - flat.length(), moved.0[usize::from(part > 0.5)], flat);

        let off = own(2) - self.middle;
        let far = off.length();
        let out = self.head.at(around(off.x, off.z), height(off, far));
        let head = (out - far, moved.0[2], off);

        let out =
            |(_, frame, way): (f32, Mat4, Vec3)| frame.transform_vector3(way).normalize_or(Vec3::Z);
        let deep = trunk.0.max(head.0);
        if trunk.0 <= 0.0 || head.0 <= 0.0 {
            return (deep, out(if head.0 > trunk.0 { head } else { trunk }));
        }
        // In both, at the neck: the way goes over from one to the other.
        let part = head.0 * head.0 / (head.0 * head.0 + trunk.0 * trunk.0);
        (deep, out(trunk).lerp(out(head), part))
    }

    /// The nodes of the hips, the chest and the head.
    pub fn nodes(&self) -> [usize; 3] {
        self.bones.map(|(node, _)| node)
    }
}

/// How far up the head a direction is, in squares.
fn height(off: Vec3, long: f32) -> f32 {
    let up = (off.y / long.max(1e-4)).clamp(-1.0, 1.0);
    ((up.asin() / PI + 0.5) * UP as f32).min(UP as f32 - 0.001)
}
