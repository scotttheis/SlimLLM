//! The small and larger movements of a body that stands there and is alive: it breathes,
//! shifts its weight from leg to leg, moves its fingers, now and then looks around, and does
//! a little more of it all while it talks.

use std::f32::consts::TAU;

use glam::{Quat, Vec3};

use crate::legs;
use crate::limbs::Limbs;
use crate::model::Model;
use crate::pose::Pose;
use crate::stance;

/// One breath, in seconds; breathing out takes longer than in.
const BREATH: f32 = 4.2;
const IN: f32 = 0.42;
/// Seconds on one leg, and between two larger movements.
const STAND: std::ops::Range<f32> = 4.0..9.0;
const ACT: std::ops::Range<f32> = 4.0..10.0;
/// How far the hips go to the side, for a leg of one metre.
const SHIFT: f32 = 0.066;
/// The head turns this part of the way to what the eyes look at, in at most this many
/// degrees; about this many seconds later than the eyes.
const FACE: f32 = 0.35;
const FACE_MOST: f32 = 13.0;
const FACE_LATE: f32 = 0.35;

/// Random numbers (SplitMix64).
#[derive(Clone, Debug)]
pub struct Chance(pub u64);

impl Chance {
    pub fn within(&mut self, range: std::ops::Range<f32>) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^= mixed >> 31;
        let part = (mixed >> 40) as f32 / (1u32 << 24) as f32;
        range.start + (range.end - range.start) * part
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// Looks to one side and back.
    Around,
    /// Lifts the shoulders and lets them fall.
    Shoulders,
    /// Tips the head.
    Tilt,
    /// Lifts one hand a little and closes it.
    Hand,
}

/// A larger movement.
#[derive(Clone, Copy, Debug)]
struct Act {
    what: What,
    /// 1 to its left, -1 to its right.
    side: f32,
    since: f32,
    long: f32,
}

impl Act {
    /// How much of it shows now, from 0 to 1.
    fn now(&self) -> f32 {
        let begin = (self.since / (self.long * 0.35)).clamp(0.0, 1.0);
        let end = ((self.long - self.since) / (self.long * 0.4)).clamp(0.0, 1.0);
        ease(begin) * ease(end)
    }
}

#[derive(Clone, Debug)]
pub struct Living {
    clock: f32,
    chance: Chance,
    /// On which leg it stands, from -1 (right) to 1 (left), how fast that changes, and where
    /// to.
    weight: [f32; 3],
    /// Seconds until it takes the other leg, and until the next larger movement.
    stand: f32,
    next: f32,
    act: Option<Act>,
    /// How much it is talking, from 0 to 1.
    talk: f32,
    /// How much its hands and larger movements rest, from 0 to 1.
    calm: f32,
    /// Where the face is turned, in degrees to its left and down.
    face: [f32; 2],
    /// Breathing, and moving about, are switched on.
    pub breathes: bool,
    pub sways: bool,
    /// Finger bones and the axis they close around.
    fingers: Option<Vec<(usize, Vec3)>>,
    limbs: Option<Limbs>,
}

fn ease(part: f32) -> f32 {
    part * part * (3.0 - 2.0 * part)
}

/// Bones that some characters have for breathing, and how far a full breath moves them: to its
/// left, up and forward, as parts of the length of a leg.
const RIBS: [(&str, [f32; 3]); 3] = [
    ("Breath", [0.0, 0.007, 0.014]),
    ("Rib_L", [0.012, 0.003, 0.003]),
    ("Rib_R", [-0.012, 0.003, 0.003]),
];

/// The breathing bones of this character with their moves; empty when it has none.
fn ribs(model: &Model) -> Vec<(usize, Vec3)> {
    let found = RIBS.iter().filter_map(|(name, by)| {
        let node = model.nodes.iter().position(|node| node.name == *name)?;
        Some((node, Vec3::from_array(*by)))
    });
    found.collect()
}

/// How far in the breath is, from 0 (out) to 1.
fn breath(clock: f32) -> f32 {
    let at = (clock / BREATH).fract();
    ease(if at < IN {
        at / IN
    } else {
        1.0 - (at - IN) / (1.0 - IN)
    })
}

/// A slow wander between -1 and 1 that starts at 0 and does not visibly repeat.
pub fn wander(clock: f32, seconds: f32) -> f32 {
    let wave = |seconds: f32| (clock * TAU / seconds).sin();
    0.6 * wave(seconds) + 0.4 * wave(seconds * 0.618)
}

/// Degrees: leaning forward, turning to its left, tipping to its right.
fn turned(degrees: [f32; 3]) -> Quat {
    let [x, y, z] = degrees.map(f32::to_radians);
    Quat::from_euler(glam::EulerRot::YXZ, y, x, z)
}

impl Living {
    pub fn new(seed: u64) -> Self {
        let mut chance = Chance(seed ^ 0x5EED);
        Self {
            clock: 0.0,
            weight: [0.0; 3],
            stand: chance.within(1.0..3.0),
            next: chance.within(ACT),
            act: None,
            talk: 0.0,
            calm: 0.0,
            face: [0.0; 2],
            breathes: true,
            sways: true,
            fingers: None,
            limbs: None,
            chance,
        }
    }

    pub fn clock(&self) -> f32 {
        self.clock
    }

    /// How far the breath is in, from 0 to 1, and on which leg it stands, from -1 (right) to 1.
    pub fn soft(&self) -> (f32, f32) {
        let on = |switched: bool| f32::from(u8::from(switched));
        (
            breath(self.clock) * on(self.breathes),
            self.weight[0] * on(self.sways),
        )
    }

    /// How far it is looking away from what the eyes follow, from 0 to 1.
    pub fn away(&self) -> f32 {
        let around = self.act.filter(|act| act.what == What::Around);
        around
            .filter(|_| self.sways)
            .map_or(0.0, |act| act.now() * (1.0 - self.calm))
    }

    /// While it does something on purpose (1) it does not also look around or use its hands.
    pub fn calm(&mut self, calm: f32) {
        self.calm = calm;
    }

    /// Moves on. `look` is where the eyes want to go, seen from the resting head.
    pub fn step(&mut self, seconds: f32, look: [f32; 2], talking: bool) {
        self.clock += seconds;
        let nearer = |late: f32| 1.0 - (-seconds / late).exp();
        self.talk += (f32::from(u8::from(talking)) - self.talk) * nearer(0.4);
        for (now, wanted) in self.face.iter_mut().zip(look) {
            let wanted = (wanted * FACE).clamp(-FACE_MOST, FACE_MOST);
            *now += (wanted - *now) * nearer(FACE_LATE);
        }
        self.stand -= seconds;
        if self.stand <= 0.0 {
            self.stand = self.chance.within(STAND);
            let side = if self.weight[2] > 0.0 { -1.0 } else { 1.0 };
            self.weight[2] = side * self.chance.within(0.45..1.0);
        }
        // A heavy body starts and stops slowly.
        let [now, speed, to] = self.weight;
        let speed = speed + ((to - now) * 6.0 - speed * 4.9) * seconds;
        self.weight = [now + speed * seconds, speed, to];
        self.next -= seconds;
        if let Some(act) = &mut self.act {
            act.since += seconds;
            if act.since >= act.long {
                self.act = None;
            }
        } else if self.next <= 0.0 {
            self.next = self.chance.within(ACT);
            self.act = Some(self.choose());
        }
    }

    fn choose(&mut self) -> Act {
        let pick = self.chance.within(0.0..4.0);
        let (what, long) = match pick {
            // Whoever is talking looks at the other one.
            pick if pick < 1.3 && self.talk < 0.5 => (What::Around, 3.4),
            pick if pick < 2.2 => (What::Shoulders, 1.8),
            pick if pick < 3.0 => (What::Tilt, 2.8),
            _ => (What::Hand, 2.6),
        };
        let left = self.chance.within(0.0..1.0) < 0.5;
        Act {
            what,
            side: if left { 1.0 } else { -1.0 },
            since: 0.0,
            long: long * self.chance.within(0.85..1.25),
        }
    }

    /// `rest` as it is at this moment.
    pub fn body(&mut self, model: &Model, rest: &Pose) -> Pose {
        let mut pose = rest.clone();
        let sways = f32::from(u8::from(self.sways));
        let free = (1.0 - self.calm) * sways;
        let (clock, talk) = (self.clock, self.talk * free);
        let air = if self.breathes { breath(clock) } else { 0.0 };
        // With ribs of its own the chest itself widens, and the rest of the body hardly moves.
        let ribs = ribs(model);
        let tips = if ribs.is_empty() { air } else { 0.15 * air };
        let slow = |seconds: f32| wander(clock, seconds) * sways;
        let [nod, look, tip, lean, turn] = [11.0, 13.7, 17.3, 9.1, 15.1].map(slow);
        let on = self.weight[0] * sways;
        let [left, down] = self.face;
        // Talking: the head keeps time, the hands join in.
        let beat = talk * (0.6 * slow(1.7) + 0.4 * slow(1.1));
        let show = |what: What| {
            let act = self.act.filter(|act| act.what == what);
            act.map_or((0.0, 0.0), |act| (act.now() * free, act.side))
        };
        let (around, side) = show(What::Around);
        let around = around * side;
        let (tilt, side) = show(What::Tilt);
        let tilt = tilt * side;
        let shrug = show(What::Shoulders).0;
        let (hand, hand_side) = show(What::Hand);
        let moves = [
            // The hip over the standing leg goes up, the shoulders answer the other way, and
            // the head stays level.
            ("hips", [0.0, 4.5 * on + 1.2 * turn, 5.4 * on]),
            (
                "spine",
                [0.9 * nod, 2.2 * turn - 3.0 * on, 1.5 * lean - 4.4 * on],
            ),
            (
                "chest",
                [
                    -2.2 * tips - 3.5 * shrug,
                    8.0 * around + 0.12 * left + 3.0 * talk * slow(3.7),
                    -0.6 * lean - 3.6 * on,
                ],
            ),
            (
                "neck",
                [
                    0.9 * tips + 0.8 * nod + 0.35 * down,
                    2.0 * look + 0.4 * left + 11.0 * around,
                    1.1 * tip + 1.1 * on - 4.0 * tilt,
                ],
            ),
            (
                "head",
                [
                    0.6 * tips + 2.2 * nod + 0.65 * down + 4.2 * beat + 1.5 * tilt.abs(),
                    3.8 * look + 0.48 * left + 17.0 * around + 3.5 * talk * slow(2.9),
                    1.9 * tip - 0.9 * lean + 1.1 * on - 7.0 * tilt,
                ],
            ),
        ];
        let mut bend = |bone: &str, degrees: [f32; 3]| {
            if let Some(&node) = model.bones.get(bone) {
                pose.lean(node, turned(degrees));
            }
        };
        for (bone, degrees) in moves {
            bend(bone, degrees);
        }
        for (name, out, other) in [("left", 1.0_f32, 0.0), ("right", -1.0, 31.0)] {
            // Neither arm does what the other one does.
            let own = |seconds: f32| wander(clock, seconds) * 0.5 + wander(clock + other, seconds);
            let own = |seconds: f32| (own(seconds) - wander(other, seconds)) * sways;
            let hand = if hand_side == out { hand } else { 0.0 };
            let lift = talk * (9.0 + 15.0 * own(2.3).abs()) + 30.0 * hand;
            // The shoulders rise with the breath; the arms go on hanging down.
            let rise = 1.2 * tips + 0.8 * air + 7.5 * shrug;
            bend(&format!("{name}Shoulder"), [0.0, 0.0, rise * out]);
            bend(
                &format!("{name}UpperArm"),
                [
                    1.6 * own(12.1) - 0.2 * lift,
                    0.0,
                    (0.5 * own(10.3).abs() - 0.8 * rise) * out + 2.4 * on,
                ],
            );
            bend(
                &format!("{name}LowerArm"),
                [
                    -2.4 * own(8.3) - lift,
                    0.0,
                    (own(7.1).abs() + 0.12 * lift) * out,
                ],
            );
            bend(
                &format!("{name}Hand"),
                [3.0 * own(6.7) + 0.35 * lift, 4.5 * own(9.7), 0.0],
            );
        }
        self.close_fingers(model, rest, &mut pose, (hand, hand_side));
        let limbs = self.limbs.get_or_insert_with(|| Limbs::of(model));
        limbs.stir(&mut pose, clock, air, sways);
        let size = legs::length(model, rest).unwrap_or(0.8);
        for (node, by) in ribs {
            pose.shift(model, node, by * (size * air));
        }
        if let (Some(&hips), Some(long)) = (model.bones.get("hips"), legs::length(model, rest)) {
            let aside = Vec3::new(on, 0.0, 0.15 * lean) * (SHIFT * long);
            pose.shift(model, hips, aside);
            pose.update(model);
            legs::plant(model, rest, &mut pose);
        } else {
            pose.update(model);
        }
        pose
    }

    fn close_fingers(
        &mut self,
        model: &Model,
        rest: &Pose,
        pose: &mut Pose,
        (hand, side): (f32, f32),
    ) {
        let fingers = self
            .fingers
            .get_or_insert_with(|| stance::fingers(model, rest));
        if !self.sways {
            return;
        }
        for (at, (node, axis)) in fingers.iter().enumerate() {
            // Three bones for each finger, four fingers for each hand; the left one first.
            let finger = (at / 3) as f32;
            let left = at < 12;
            let hand = if (side > 0.0) == left { hand } else { 0.0 };
            let own = wander(self.clock + finger * 7.0, 5.9 + finger * 0.37)
                - wander(finger * 7.0, 5.9 + finger * 0.37);
            let talk =
                self.talk * (1.0 - self.calm) * 6.0 * wander(self.clock + finger * 0.15, 2.1);
            let degrees = 4.0 * own + talk + 13.0 * hand;
            pose.lean(*node, Quat::from_axis_angle(*axis, degrees.to_radians()));
        }
    }
}
