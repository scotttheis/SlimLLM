//! Folded arms, fitted to one body: both forearms lie on the chest, the right one in front of
//! the left one. The left hand comes up from behind it and rests on the right upper arm; the
//! right hand is tucked behind the left upper arm.

use glam::Vec3;

use crate::fit::{Ball, Front};
use crate::gesture::{Arm, Style, palm};
use crate::model::Model;
use crate::pose::Pose;
use crate::reach::Limb;
use crate::stance;

/// What gives way when arms lie on each other and on clothes: this much is left of the thickness.
pub const SOFT: f32 = 0.75;
/// An arm's middle may be this much of its thickness inside clothes.
const SUNK: f32 = 0.45;
/// Where the forearms cross, the front one may lie this much nearer to the other's middle than
/// their thickness: what is behind cannot be seen, and a long way round would lift it off.
const CROSS: f32 = 0.6;
/// A wrist bends no further than this, in degrees.
const WRIST: f32 = 32.0;

/// One arm with its clothes. Places are in the room, with the body at ease.
pub struct Sleeve<'a> {
    pub limb: &'a Limb,
    pub shoulder: Vec3,
    /// Half as thick as the upper arm, the forearm at the elbow, and the wrist.
    pub thick: [f32; 3],
    /// How far the upper arm's sleeve stands out.
    outside: f32,
}

/// One arm as it could lie there.
#[derive(Clone, Debug, Default)]
pub struct Lying {
    pub arm: Arm,
    pub cost: f32,
    pub balls: Vec<Ball>,
}

/// How far the points around a bone are from it, in the part of the way `from`..`to`.
fn thick(points: &[Vec3], [a, b]: [Vec3; 2], [from, to]: [f32; 2], most: f32) -> f32 {
    let way = b - a;
    let mut far: Vec<f32> = points
        .iter()
        .filter_map(|point| {
            let part = (*point - a).dot(way) / way.length_squared();
            (from..to)
                .contains(&part)
                .then(|| point.distance(a + way * part))
        })
        .collect();
    far.sort_by(f32::total_cmp);
    let usual = far.get((far.len() as f32 * most) as usize).copied();
    // Wide sleeves hang down; what is under them counts.
    let long = way.length();
    usual.map_or(0.15 * long, |far| far.clamp(0.08 * long, 0.34 * long))
}

impl<'a> Sleeve<'a> {
    pub fn new(model: &Model, rest: &Pose, limb: &'a Limb) -> Self {
        let [shoulder, elbow, wrist] = limb.nodes().map(|node| rest.position(node));
        let upper = stance::points_of(rest, model, limb.upper, Some(limb.nodes()[1]));
        let fore = stance::points_of(rest, model, limb.nodes()[1], Some(limb.nodes()[2]));
        Self {
            limb,
            shoulder,
            thick: [
                thick(&upper, [shoulder, elbow], [0.4, 0.9], 0.6),
                thick(&fore, [elbow, wrist], [0.05, 0.4], 0.6),
                thick(&fore, [elbow, wrist], [0.6, 0.95], 0.6),
            ],
            // A wide sleeve hangs down to the front when the arm comes up.
            outside: 1.15 * thick(&upper, [shoulder, elbow], [0.55, 0.9], 0.93),
        }
    }

    /// The hand, half as thick as it is.
    pub fn hand(&self) -> f32 {
        0.13 * self.limb.hand_long
    }

    /// The arm with its forearm rising by `rise` and coming forward by `ahead` degrees; its
    /// middle knuckle goes as near to `touch` as the wrist lets it.
    fn lay(&self, upper: Vec3, rise: f32, ahead: f32, touch: Vec3) -> (Vec3, Vec3, Vec<Ball>) {
        let [long, fore] = self.limb.lengths;
        let (up, level) = rise.to_radians().sin_cos();
        let (forward, inward) = ahead.to_radians().sin_cos();
        let way = Vec3::new(-self.limb.out * level * inward, up, level * forward);
        let elbow = self.shoulder + upper * long;
        let wrist = elbow + way * fore;
        let wanted = (touch - wrist).normalize_or(way);
        let bend = way.angle_between(wanted);
        let part = (WRIST.to_radians() / bend.max(1e-3)).min(1.0);
        let along = way.lerp(wanted, part).normalize_or(way);
        let [thick, at_elbow, at_wrist] = self.thick;
        let mut balls = vec![(self.shoulder.lerp(elbow, 0.8), thick)];
        balls.extend([0.0, 0.17, 0.33, 0.5, 0.67, 0.83, 1.0].map(|part| {
            let thick = at_elbow + (at_wrist - at_elbow) * part;
            (elbow.lerp(wrist, part), thick)
        }));
        balls.extend(
            [0.3, 0.6, 1.0].map(|part| (wrist + along * (part * self.limb.hand_long), self.hand())),
        );
        (way, along, balls)
    }

    /// The best way to lay the forearm, the upper arm being where it is. `tries` says what a
    /// possible one costs besides being in the body.
    pub fn best(
        &self,
        front: &Front,
        upper: Vec3,
        touch: Vec3,
        extra: impl Fn(&[Ball]) -> f32,
    ) -> Lying {
        let mut best = Lying {
            cost: f32::MAX,
            ..Lying::default()
        };
        for rise in 0..13 {
            for ahead in 0..15 {
                let (rise, ahead) = (4.0 * rise as f32 - 4.0, 6.0 * ahead as f32 - 40.0);
                let (fore, along, balls) = self.lay(upper, rise, ahead, touch);
                let knuckle = balls[8].0.lerp(balls[9].0, 0.5);
                let deep: f32 = balls[1..]
                    .iter()
                    .map(|(at, thick)| {
                        // Loose clothes give way, as long as the arm is seen before them.
                        0.7 * front.deep((*at, SOFT * thick))
                            + 8.0 * front.deep((*at, -SUNK * thick))
                    })
                    .sum();
                // It rests on the chest and does not float before it.
                let off: f32 = balls[3..7].iter().map(|ball| front.off(*ball)).sum();
                let cost = deep
                    + 0.35 * off
                    + 3.0 * knuckle.distance(touch)
                    + 0.003 * (rise - 12.0).abs()
                    + extra(&balls);
                if cost < best.cost {
                    best = Lying {
                        cost,
                        balls,
                        arm: Arm {
                            level: 1.0,
                            upper,
                            fore,
                            palm: palm(along, Vec3::NEG_Z),
                            curl: [-0.5; 4],
                        },
                    };
                }
            }
        }
        best
    }
}

/// How far the balls of one arm are from lying in front of the other.
fn before_it(one: &[Ball], other: &[Ball]) -> f32 {
    let pairs = one.iter().flat_map(|a| other.iter().map(move |b| (a, b)));
    pairs
        .map(|(a, b)| {
            let (near, by) = (CROSS * (a.1 + b.1), a.0 - b.0);
            let room = near * near - by.x * by.x - by.y * by.y;
            (room.max(0.0).sqrt() - by.z).max(0.0) * f32::from(u8::from(room > 0.0))
        })
        .sum()
}

/// Both arms folded, the left one first.
pub fn folded(
    model: &Model,
    rest: &Pose,
    [left, right]: [&Limb; 2],
    front: &Front,
    fold: Style,
) -> [Arm; 2] {
    let [left, right] = [left, right].map(|limb| Sleeve::new(model, rest, limb));
    // Degrees outwards, how much less it likes to go further, and how far down the right upper
    // arm the left hand lies.
    let (wide, narrow, down) = match fold {
        Style::Male => (3.0, 1.0, 0.75),
        Style::Female => (-3.0, 2.5, 0.84),
    };
    let mut best = (f32::MAX, [Arm::default(); 2]);
    for at in 0..10 * 5 * 4 {
        let [ahead, wider, more] = [at % 10, at / 10 % 5, at / 50].map(|n| n as f32);
        let (ahead, wider, more) = (5.0 * ahead + 6.0, 5.0 * wider, 6.0 * more);
        let upper = |sleeve: &Sleeve, ahead: f32| {
            let [out, ahead] = [wide + wider, ahead].map(|angle| angle.to_radians().tan());
            Vec3::new(sleeve.limb.out * out, -1.0, ahead).normalize()
        };
        let uppers = [upper(&left, ahead), upper(&right, ahead + more)];
        // On the front of the right upper arm, above the elbow.
        let on = right.shoulder + uppers[1] * (down * right.limb.lengths[0]);
        let before = Vec3::new(0.5, 0.0, 1.0);
        let before = (before - before.project_onto_normalized(uppers[1])).normalize_or(Vec3::Z);
        let touch = on + before * (right.outside + left.hand());
        let under = left.best(front, uppers[0], touch, |_| 0.0);
        // Between the left upper arm and the chest.
        let beside = left.shoulder + uppers[0] * (0.82 * left.limb.lengths[0]);
        let tuck = beside + Vec3::new(-1.0, 0.0, -0.6) * left.thick[0];
        let forearm = &under.balls[2..];
        let over = right.best(front, uppers[1], tuck, |balls| {
            // It lies on the left one; only the hand may go behind that.
            12.0 * before_it(&balls[1..6], forearm)
        });
        let cost = under.cost + over.cost + 0.003 * (narrow * wider + ahead + 0.5 * more);
        if cost < best.0 {
            let mut arms = [under.arm, over.arm];
            let hand = under.balls[9].0;
            let along = hand - under.balls[7].0;
            arms[0].palm = palm(along, on - hand);
            arms[0].curl = match fold {
                Style::Male => [-0.6, -0.55, -0.5, -0.4],
                Style::Female => [-0.1, 0.0, 0.05, 0.1],
            };
            arms[1].curl = [0.45; 4];
            best = (cost, arms);
        }
    }
    best.1
}
