//! What being picked up and moved does to a body: it stays behind, swings on and settles.
//! The head and the arms take longer than the back.

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::pose::Pose;
use crate::spring::Travel;

/// A mouse moves in jerks: they are spread over about this many seconds.
const SMOOTH: f32 = 0.045;
/// Metres and radians for each second. Faster is felt as this.
const FASTEST: f32 = 4.5;
const FASTEST_TURN: f32 = 9.0;
/// What is still to come is never more than this.
const MOST: f32 = 1.2;
const MOST_TURN: f32 = 2.5;
/// Steps for each second.
const PACE: f32 = 120.0;

/// A weight on a spring that is fixed to the character: `along` in metres, `turn` in radians.
#[derive(Clone, Copy, Debug, Default)]
struct Weight {
    away: [f32; 4],
    speed: [f32; 4],
}

impl Weight {
    /// `quick`: how fast it swings; `calm`: 1 does not swing on at all.
    fn step(&mut self, by: [f32; 4], seconds: f32, quick: f32, calm: f32) {
        let weights = self.away.iter_mut().zip(&mut self.speed);
        for ((away, speed), by) in weights.zip(by) {
            let pull = -quick * quick * *away - 2.0 * calm * quick * *speed;
            *speed += pull * seconds;
            *away += *speed * seconds - by;
        }
    }

    fn largest(&self) -> f32 {
        self.away
            .iter()
            .fold(0.0, |most, away| most.max(away.abs()))
    }

    /// Degrees to its left, up, forward, and turned: `each` for a metre (a radian), and
    /// never more than `most`.
    fn degrees(&self, each: f32, most: f32) -> [f32; 4] {
        self.away.map(|away| most * (away * each / most).tanh())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Carry {
    /// Moved by the mouse, but not yet felt.
    ahead: Travel,
    back: Weight,
    head: Weight,
    limbs: Weight,
}

/// The turn that moves what points up (or, with -1, down) towards a direction.
fn towards(up: f32, left: f32, forward: f32) -> Quat {
    let axis = Vec3::new(forward, 0.0, -left) * up;
    Quat::from_scaled_axis(axis * std::f32::consts::PI / 180.0)
}

impl Carry {
    /// The character was moved by this much.
    pub fn push(&mut self, by: Travel) {
        if by.along.is_finite() && by.turn.is_finite() {
            self.ahead.along = (self.ahead.along + by.along).clamp_length_max(MOST);
            self.ahead.turn = (self.ahead.turn + by.turn).clamp(-MOST_TURN, MOST_TURN);
        }
    }

    /// Moves on by `seconds`; returns how far the character went meanwhile.
    pub fn step(&mut self, seconds: f32) -> Travel {
        let part = 1.0 - (-seconds / SMOOTH).exp();
        let most = FASTEST_TURN * seconds;
        let now = Travel {
            along: (self.ahead.along * part).clamp_length_max(FASTEST * seconds),
            turn: (self.ahead.turn * part).clamp(-most, most),
        };
        self.ahead.along -= now.along;
        self.ahead.turn -= now.turn;
        let steps = (seconds * PACE).ceil().max(1.0);
        let by = [now.along.x, now.along.y, now.along.z, now.turn].map(|by| by / steps);
        let each = seconds / steps;
        for _ in 0..steps as usize {
            self.back.step(by, each, 9.0, 0.6);
            self.head.step(by, each, 7.2, 0.6);
            self.limbs.step(by, each, 6.6, 0.54);
        }
        now
    }

    /// Bends the body; `pose` is updated by the caller. `held`: how much the left arm, the right
    /// arm and the head are busy with something, from 0 to 1; those do not swing.
    pub fn apply(&self, model: &Model, pose: &mut Pose, held: [f32; 3]) {
        let [left, up, forward, turn] = self.back.degrees(80.0, 13.0);
        let [head_left, head_up, head_forward, head_turn] = self.head.degrees(62.0, 12.0);
        let [arm_left, arm_up, arm_forward, arm_turn] = self.limbs.degrees(125.0, 29.0);
        let largest = [self.back, self.head, self.limbs].map(|weight| weight.largest());
        if largest.iter().all(|away| *away < 1e-4) {
            return;
        }
        let free = held.map(|held| 1.0 - held);
        let loose = |by: Quat, free: f32| Quat::IDENTITY.slerp(by, free);
        let mut lean = |bone: &str, by: Quat| {
            if let Some(&node) = model.bones.get(bone) {
                pose.lean(node, by);
            }
        };
        let around = |degrees: f32| Quat::from_rotation_y(degrees.to_radians());
        // The back stays behind, from the hips up. Lifted quickly it sinks together.
        let bow = Quat::from_rotation_x((-0.45 * up).to_radians());
        for (bone, part) in [("spine", 0.45), ("chest", 0.35), ("upperChest", 0.2)] {
            let by = towards(part, left, forward) * around(part * turn * 0.9);
            lean(bone, Quat::IDENTITY.slerp(bow, part) * by);
        }
        let nod = Quat::from_rotation_x((-0.7 * head_up).to_radians());
        for (bone, part) in [("neck", 0.4), ("head", 0.6)] {
            let by = towards(part, head_left, head_forward) * around(part * head_turn * 0.8);
            lean(bone, loose(loose(nod, part) * by, free[2]));
        }
        // Arms and legs hang: their ends stay behind. Falling or spinning lifts the arms.
        let lift = arm_up.max(-3.0) * 0.8 + arm_turn.abs() * 0.5;
        for (side, out, free) in [("left", 1.0, free[0]), ("right", -1.0, free[1])] {
            // Towards the body there is hardly any room.
            let room = |to: f32, least: f32| (to * out).max(-least) * out;
            let away = room(arm_left + lift * out, 3.0);
            // The arm goes along with the leaning back; what hangs does not.
            let upright = towards(1.0, -left, -forward);
            let ahead = arm_forward - arm_turn * 0.5 * out;
            lean(
                &format!("{side}UpperArm"),
                loose(towards(-0.75, away, ahead) * loose(upright, 0.7), free),
            );
            // An elbow bends forward only.
            let bend = room(arm_left, 2.0);
            lean(
                &format!("{side}LowerArm"),
                loose(towards(-0.4, bend, ahead.max(-4.0)), free),
            );
            lean(
                &format!("{side}Hand"),
                loose(towards(-0.35, bend, ahead), free),
            );
            let away = room(arm_left, 5.0) * 0.32;
            lean(
                &format!("{side}UpperLeg"),
                towards(-1.0, away, arm_forward * 0.35 + arm_up.max(0.0) * 0.25),
            );
            // And a knee backward only.
            let knee = (arm_forward * 0.4).min(0.0) - arm_up.max(0.0) * 0.45;
            lean(&format!("{side}LowerLeg"), towards(-1.0, 0.0, knee));
        }
    }
}
