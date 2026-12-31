//! What gestures need to know of one body: how long its arms are, where its chin is, and how
//! far its chest comes forward, so that folded arms lie before it and not in it.

use glam::{Quat, Vec3};

use crate::fold::folded;
use crate::gesture::{Arm, Style, palm};
use crate::model::Model;
use crate::poise;
use crate::pose::Pose;
use crate::reach::{Limb, bend};
use crate::stance;

/// How thick the forearm is at the elbow and at the wrist, for its length, and the hand.
const THICK: [f32; 3] = [0.2, 0.14, 0.1];

/// A piece of an arm: where, and how thick.
pub type Ball = (Vec3, f32);

#[derive(Clone, Debug)]
pub struct Fit {
    /// Left and right.
    pub arms: [Option<Limb>; 2],
    /// Folded, for each [`Style`].
    pub folded: [[Arm; 2]; 2],
    /// Loosely before the belly, for thinking.
    pub before: [Arm; 2],
    /// The left arm across the waist, below the right elbow, for thinking as a woman does.
    pub waist: Arm,
    /// Both hands before the belly, the right one on the left one.
    pub clasped: [Arm; 2],
    /// The bone that carries the shoulders, and how it stands at ease.
    torso: Option<(usize, Quat)>,
    /// The head, and the front of the chin as the head sees it.
    chin: Option<(usize, Vec3)>,
    /// How the right arm reaches it: where the elbow points, and how far from its place the
    /// hand is, in hands.
    elbow: [(Vec3, Vec3); 2],
}

fn rotation(pose: &Pose, node: usize) -> Quat {
    pose.world[node].to_scale_rotation_translation().1
}

/// A man's nearly straight forefinger rests on the chin from higher and further forward, in
/// hand lengths.
const RAISED: Vec3 = Vec3::new(0.0, 0.17, 0.2);

impl Fit {
    pub fn new(model: &Model, rest: &Pose) -> Self {
        let arms =
            [("left", 1.0), ("right", -1.0)].map(|(side, out)| Limb::find(model, rest, side, out));
        let points = stance::without_arms(rest, model);
        let torso = ["upperChest", "chest", "spine", "hips"];
        let torso = torso.iter().find_map(|bone| model.bones.get(*bone));
        let mut fit = Self {
            arms,
            folded: Default::default(),
            before: Default::default(),
            waist: Arm::default(),
            clasped: Default::default(),
            torso: torso.map(|&node| (node, rotation(rest, node))),
            chin: chin(model, rest, &points),
            elbow: [(Vec3::NEG_Y, Vec3::ZERO); 2],
        };
        if let [Some(left), Some(right)] = &fit.arms {
            let front = Front::new(&points, left.long());
            fit.folded = [Style::Male, Style::Female]
                .map(|fold| folded(model, rest, [left, right], &front, fold));
            let (arm, lower) = lay(rest, left, &front, 1.0, 0.3);
            fit.before = [arm, arm];
            let mut elbow = fit.elbow;
            elbow[0] = fit.find_elbow(rest, right, &front, &lower);
            (elbow[1], fit.waist) = poise::thinking(model, rest, &fit, [left, right], &front);
            fit.clasped = poise::clasped(model, rest, &fit, [left, right], &points);
            fit.elbow = elbow;
        }
        fit
    }

    /// How the upper body has turned since it stood at ease.
    pub fn torso(&self, pose: &Pose) -> Quat {
        self.torso.map_or(Quat::IDENTITY, |(node, rest)| {
            rotation(pose, node) * rest.inverse()
        })
    }

    /// Puts the right hand to the chin, wherever the head is now.
    pub fn to_chin(&self, pose: &Pose, arm: &mut Arm, style: Style) {
        let (pole, mut off) = self.elbow[style as usize];
        if style == Style::Male {
            off += RAISED;
        }
        self.chin_by(pose, arm, (pole, off));
    }

    /// The same with the elbow somewhere else.
    pub fn chin_by(&self, pose: &Pose, arm: &mut Arm, (pole, off): (Vec3, Vec3)) {
        let (Some((head, chin)), Some(limb)) = (self.chin, &self.arms[1]) else {
            arm.level = 0.0;
            return;
        };
        let back = self.torso(pose).inverse();
        let shoulder = pose.position(limb.upper);
        let chin = back * (pose.world[head].transform_point3(chin) - shoulder);
        let along = Vec3::new(0.3, 0.95, -0.12).normalize();
        let facing = Vec3::new(0.35, 0.0, -1.0);
        // The knuckles are just below the chin, the fingers fold under it.
        let knuckles = chin + (Vec3::new(-0.05, -0.3, 0.05) + off) * limb.hand_long;
        let wrist = knuckles - along * limb.knuckle;
        (arm.upper, arm.fore) = bend(wrist, limb.lengths, pole);
        arm.palm = palm(along, facing);
    }

    /// Tries where the elbow can be with the hand at the chin: out of the body and off the
    /// `other` arm, but near.
    fn find_elbow(&self, rest: &Pose, limb: &Limb, front: &Front, other: &[Ball]) -> (Vec3, Vec3) {
        let shoulder = rest.position(limb.upper);
        let [upper, fore] = limb.lengths;
        let mut best = (f32::MAX, self.elbow[0]);
        for try_ in 0..8 * 8 * 7 {
            let [out, ahead, further] = [try_ % 8, try_ / 8 % 8, try_ / 64].map(|n| n as f32);
            let pole = Vec3::new(limb.out * (0.2 * out - 0.4), -1.0, 0.35 * ahead);
            let elbow_at = (pole, Vec3::Z * (0.07 * further));
            let mut arm = Arm::default();
            self.chin_by(rest, &mut arm, elbow_at);
            let elbow = shoulder + arm.upper * upper;
            let wrist = elbow + arm.fore * fore;
            let mut balls = vec![(shoulder.lerp(elbow, 0.75), 0.1 * upper)];
            balls.extend(forearm(elbow, wrist, 0.75 * fore));
            let cost = 15.0 * (front.all(&balls) + meet(&balls, other))
                + 0.05 * (0.2 * out - 0.4).abs()
                + 0.02 * ahead
                + 0.08 * further;
            if cost < best.0 {
                best = (cost, elbow_at);
            }
        }
        best.1
    }
}

fn forearm(elbow: Vec3, wrist: Vec3, long: f32) -> [Ball; 6] {
    [0.0, 0.2, 0.4, 0.6, 0.8, 1.0].map(|part| {
        let thick = THICK[0] + (THICK[1] - THICK[0]) * part;
        (elbow.lerp(wrist, part), thick * long)
    })
}

/// How far the balls of two arms are in each other.
fn meet(one: &[Ball], other: &[Ball]) -> f32 {
    let pairs = one.iter().flat_map(|a| other.iter().map(move |b| (a, b)));
    pairs
        .map(|(a, b)| (1.15 * (a.1 + b.1) - a.0.distance(b.0)).max(0.0))
        .sum()
}

/// The front of the chin, as the head bone sees it.
fn chin(model: &Model, rest: &Pose, points: &[Vec3]) -> Option<(usize, Vec3)> {
    let &head = model.bones.get("head")?;
    let at = rest.position(head);
    let top = points.iter().fold(at.y, |top, point| top.max(point.y));
    let eyes = model.bones.get("leftEye").map(|&eye| rest.position(eye).y);
    let tall = top - at.y;
    let eyes = eyes.filter(|y| *y > at.y).unwrap_or(at.y + 0.4 * tall);
    let near: Vec<Vec3> = points
        .iter()
        .copied()
        .filter(|p| (p.x - at.x).abs() < 0.06 * tall && p.z > at.z)
        .collect();
    let step = 0.02 * tall;
    // From the eyes down, how far forward the face is; under the chin it goes back.
    let rows = |row: i32| {
        let y = eyes - row as f32 * step;
        let row = near.iter().filter(|p| (p.y - y).abs() < 1.5 * step);
        (y, row.fold(f32::MIN, |most, p| most.max(p.z)))
    };
    let face = (2..12).map(|row| rows(row).1).fold(f32::MIN, f32::max);
    let lowest = eyes - at.y + 0.25 * tall;
    let last = (2..(lowest / step) as i32)
        .map(rows)
        .take_while(|(_, z)| *z > face - 0.3 * (face - at.z))
        .last();
    let (y, z) = last.unwrap_or((at.y, at.z + 0.3 * tall));
    let place = Vec3::new(at.x, y, z);
    Some((head, rest.world[head].inverse().transform_point3(place)))
}

/// How far forward the body comes, seen from the front.
pub struct Front {
    from: [f32; 2],
    cell: f32,
    rows: Vec<[f32; Self::WIDE]>,
}

impl Front {
    const WIDE: usize = 96;

    pub fn new(points: &[Vec3], arm: f32) -> Self {
        let cell = arm * 0.025;
        let mut lowest = f32::MAX;
        let mut highest = f32::MIN;
        for point in points {
            lowest = lowest.min(point.y);
            highest = highest.max(point.y);
        }
        let tall = ((highest - lowest).clamp(0.0, 10.0) / cell) as usize + 1;
        let mut front = Self {
            from: [-0.5 * cell * Self::WIDE as f32, lowest],
            cell,
            rows: vec![[f32::MIN; Self::WIDE]; tall],
        };
        for point in points {
            let (column, row) = front.place(point.x, point.y);
            // Small gaps between the points are closed.
            for row in row - 2..=row + 2 {
                for column in column - 2..=column + 2 {
                    if let Some(cell) = front.at(column, row) {
                        *cell = cell.max(point.z);
                    }
                }
            }
        }
        front
    }

    fn place(&self, x: f32, y: f32) -> (i32, i32) {
        let [column, row] = [x - self.from[0], y - self.from[1]].map(|far| far / self.cell);
        (column.floor() as i32, row.floor() as i32)
    }

    fn at(&mut self, column: i32, row: i32) -> Option<&mut f32> {
        let row = self.rows.get_mut(usize::try_from(row).ok()?)?;
        row.get_mut(usize::try_from(column).ok()?)
    }

    fn all(&self, balls: &[Ball]) -> f32 {
        balls.iter().map(|ball| self.deep(*ball)).sum()
    }

    /// How far a ball floats before the body.
    pub fn off(&self, (place, thick): Ball) -> f32 {
        let (column, row) = self.place(place.x, place.y);
        let row = usize::try_from(row).ok().and_then(|row| self.rows.get(row));
        let cell = row.zip(usize::try_from(column).ok());
        let front = cell.and_then(|(row, column)| row.get(column));
        front
            .filter(|z| **z > f32::MIN)
            .map_or(0.0, |z| (place.z - thick - z).max(0.0))
    }

    /// How deep a ball is in the body.
    pub fn deep(&self, (place, thick): Ball) -> f32 {
        let (column, row) = self.place(place.x, place.y);
        let row = usize::try_from(row).ok().and_then(|row| self.rows.get(row));
        let cell = row.zip(usize::try_from(column).ok());
        let front = cell.and_then(|(row, column)| row.get(column));
        front.map_or(0.0, |z| (z + thick - place.z).max(0.0))
    }
}

/// Lays one arm before the body. `low`: how far below the shoulder, in upper arms; `past`: where
/// the wrist is, from the middle (0) to its own shoulder (1).
/// Returns it with the balls it is made of.
fn lay(rest: &Pose, limb: &Limb, front: &Front, low: f32, past: f32) -> (Arm, Vec<Ball>) {
    let shoulder = rest.position(limb.upper);
    let [upper, fore] = limb.lengths;
    let mut best: Option<(f32, Arm, Vec<Ball>)> = None;
    for at in 0..32 * 8 * 4 * 5 * 3 {
        let [ahead, side] = [at % 32, at / 32 % 8];
        let [lower, forward] = [at / 256 % 4, at / 1024 % 5];
        let less = 0.2 * (at / 5120) as f32;
        let wrist = Vec3::new(
            shoulder.x * (past + less - 1.0),
            -(low + 0.07 * lower as f32) * upper,
            0.02 * (ahead + 1) as f32 * limb.long(),
        );
        if wrist.length() > 0.985 * (upper + fore) {
            continue;
        }
        let pole = Vec3::new(
            limb.out * 0.25 * side as f32,
            -1.0,
            0.3 * forward as f32 - 0.1,
        );
        let (u, f) = bend(wrist, limb.lengths, pole);
        let elbow = shoulder + u * upper;
        let wrist = elbow + f * fore;
        // The hand goes on, a little back around the other arm.
        let along = Vec3::new(f.x, 0.6 * f.y, f.z.min(0.0) - 0.05).normalize();
        let mut balls = vec![(shoulder.lerp(elbow, 0.75), 0.1 * upper)];
        balls.extend(forearm(elbow, wrist, fore));
        balls.extend(
            [0.35, 0.7, 1.0].map(|part| (wrist + along * (part * limb.hand_long), THICK[2] * fore)),
        );
        // Close to the body, the forearm nearly level, the elbow not far out.
        let cost = 60.0 * front.all(&balls)
            + wrist.z
            + 0.2 * less * upper
            + 0.1 * (elbow.z - shoulder.z).max(0.0)
            + 0.5 * (elbow.y - wrist.y + 0.12 * fore).abs()
            + 0.4 * ((elbow.x - shoulder.x) * limb.out).max(0.0)
            + 0.4 * (0.07 * lower as f32) * upper;
        if best.as_ref().is_none_or(|(least, ..)| cost < *least) {
            let arm = Arm {
                level: 1.0,
                upper: u,
                fore: f,
                palm: palm(along, Vec3::new(0.0, -0.25, -1.0)),
                curl: [-0.8, -0.75, -0.7, -0.6],
            };
            best = Some((cost, arm, balls));
        }
    }
    best.map(|(_, arm, balls)| (arm, balls)).unwrap_or_default()
}
