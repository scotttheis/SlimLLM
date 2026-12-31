//! Where the arms go for a woman's thinking and bowing, fitted to one body as in `fold.rs`.

use glam::Vec3;

use crate::female::BOW;
use crate::fit::{Ball, Fit, Front};
use crate::fold::{SOFT, Sleeve};
use crate::gesture::{Aim, Arm, palm};
use crate::model::Model;
use crate::playing::body;
use crate::pose::Pose;
use crate::reach::{Limb, bend};
use crate::stance;

/// How deep these pieces of an arm are in the body; clothes give way a little.
fn deep(front: &Front, balls: &[Ball]) -> f32 {
    let all = balls
        .iter()
        .map(|(at, thick)| front.deep((*at, SOFT * thick)) + 6.0 * front.deep((*at, -0.3 * thick)));
    all.sum()
}

/// The forearm in pieces, from the elbow to the wrist.
fn forearm(sleeve: &Sleeve, elbow: Vec3, wrist: Vec3) -> [Ball; 6] {
    let [_, thick, thin] = sleeve.thick;
    [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]
        .map(|part| (elbow.lerp(wrist, part), thick + (thin - thick) * part))
}

/// Where the right elbow is with the hand at the chin (see `Fit::chin_by`), low and near the
/// body, and the left arm across the waist with its hand below that elbow.
pub fn thinking(
    model: &Model,
    rest: &Pose,
    fit: &Fit,
    [left, right]: [&Limb; 2],
    front: &Front,
) -> ((Vec3, Vec3), Arm) {
    let [left, right] = [left, right].map(|limb| Sleeve::new(model, rest, limb));
    let [long, fore] = right.limb.lengths;
    let mut best = (f32::MAX, (Vec3::NEG_Y, Vec3::ZERO), Vec3::ZERO);
    for at in 0..8 * 10 * 6 {
        let [aside, ahead, further] = [at % 8, at / 8 % 10, at / 80].map(|n| n as f32);
        let pole = Vec3::new(-0.15 * aside + 0.45, -1.0, 0.15 * ahead);
        let way = (pole, Vec3::new(0.0, 0.18, 0.1 * further));
        let mut arm = Arm::default();
        fit.chin_by(rest, &mut arm, way);
        let elbow = right.shoulder + arm.upper * long;
        let balls = forearm(&right, elbow, elbow + arm.fore * fore);
        let cost = deep(front, &balls)
            + 0.5 * (elbow.y - right.shoulder.y + 0.8 * long).max(0.0)
            + 0.9 * (right.shoulder.x - elbow.x).max(0.0)
            + 0.15 * elbow.z
            + 0.05 * further * fore;
        if cost < best.0 {
            best = (cost, way, elbow);
        }
    }
    let (_, way, elbow) = best;
    let below = elbow - Vec3::Y * (right.thick[1] + left.hand());
    let mut across = (f32::MAX, Arm::default());
    for at in 0..12 * 5 {
        let [ahead, wider] = [at % 12, at / 12].map(|n| n as f32);
        let [out, ahead] = [5.0 * wider, 5.0 * ahead].map(|angle| angle.to_radians().tan());
        let upper = Vec3::new(out, -1.0, ahead).normalize();
        let lying = left.best(front, upper, below, |_| 0.0);
        let cost = lying.cost + 0.05 * (out + ahead);
        if cost < across.0 {
            // The palm carries the elbow.
            let along = lying.balls[9].0 - lying.balls[7].0;
            let arm = Arm {
                palm: palm(along, Vec3::new(0.0, 0.8, -0.6)),
                curl: [-0.5, -0.4, -0.3, -0.2],
                ..lying.arm
            };
            across = (cost, arm);
        }
    }
    (way, across.1)
}

/// Both hands low before the belly, the right one on the left one. They stay there while she
/// bows, so they have to be before the bent body too.
pub fn clasped(
    model: &Model,
    rest: &Pose,
    fit: &Fit,
    limbs: [&Limb; 2],
    points: &[Vec3],
) -> [Arm; 2] {
    let sleeves = limbs.map(|limb| Sleeve::new(model, rest, limb));
    let middle = |pose: &Pose| {
        let [left, right] = limbs.map(|limb| pose.position(limb.upper));
        left.midpoint(right)
    };
    let mut bowed = rest.clone();
    let aim = Aim {
        bow: BOW,
        ..Aim::default()
    };
    body(model, rest, &mut bowed, &aim);
    // The bent body as its own shoulders see it.
    let (back, from, to) = (fit.torso(&bowed).inverse(), middle(&bowed), middle(rest));
    let mut all = stance::without_arms(&bowed, model);
    for point in &mut all {
        *point = back * (*point - from) + to;
    }
    all.extend_from_slice(points);
    let front = Front::new(&all, limbs[0].long());

    let mut under: Option<Vec3> = None;
    [0, 1].map(|which| {
        let sleeve = &sleeves[which];
        let limb = sleeve.limb;
        let along = Vec3::new(-0.62 * limb.out, -0.78, 0.0).normalize();
        let mut best = (f32::MAX, Arm::default(), Vec3::ZERO);
        for at in 0..40 * 6 * 4 {
            let [ahead, side, low] = [at % 40, at / 40 % 6, at / 240].map(|n| n as f32);
            let knuckle = Vec3::new(
                to.x + 0.1 * limb.out * limb.knuckle,
                to.y - (0.84 - 0.05 * low) * limb.long(),
                to.z + 0.02 * ahead * limb.long(),
            );
            // The second hand lies on the first one.
            let mut off = 0.0;
            if let Some(under) = under {
                off = (knuckle.y - under.y).abs()
                    + (under.z + 1.6 * sleeve.hand() - knuckle.z).max(0.0);
            }
            let wrist = knuckle - along * limb.knuckle;
            let way = wrist - sleeve.shoulder;
            if way.length() > 0.98 * limb.long() {
                continue;
            }
            let pole = Vec3::new(limb.out, -0.2, -0.25 * side);
            let (upper, fore) = bend(way, limb.lengths, pole);
            let elbow = sleeve.shoulder + upper * limb.lengths[0];
            let mut balls = forearm(sleeve, elbow, wrist).to_vec();
            balls.push((knuckle, sleeve.hand()));
            balls.push((wrist + along * limb.hand_long, sleeve.hand()));
            let cost =
                4.0 * deep(&front, &balls) + 6.0 * off + knuckle.z + 0.1 * low * 0.05 * limb.long();
            if cost < best.0 {
                let arm = Arm {
                    level: 1.0,
                    upper,
                    fore,
                    palm: palm(along, Vec3::NEG_Z),
                    curl: [-0.6, -0.55, -0.5, -0.4],
                };
                best = (cost, arm, knuckle);
            }
        }
        under = Some(best.2);
        best.1
    })
}
