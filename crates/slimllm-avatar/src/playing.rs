//! Plays gestures: everything they ask for is followed as a spring does it, so starting,
//! stopping and changing to another one is always a smooth movement from where the body is.

use glam::{Quat, Vec3};

use crate::fit::Fit;
use crate::gesture::{self, ARM, Aim, BODY, Gesture, Numbers, Style};
use crate::legs;
use crate::model::Model;
use crate::pose::Pose;
use crate::reach::Turned;

/// How fast the body follows, and how soon it feels a change; both for each second.
pub const QUICK: f32 = 9.0;
pub const SOFT: f32 = 14.0;
/// This long after a gesture nothing of it is left.
const LEFT: f32 = 1.5;
/// A forearm turns around itself no faster than this, in radians for each second.
const TWIST: f32 = 12.0;
/// An arm that shows less of its aim than this may take another one at once.
const HARDLY: f32 = 0.002;

#[derive(Clone, Debug)]
pub struct Playing {
    now: Option<Gesture>,
    since: f32,
    /// Seconds without a gesture.
    quiet: f32,
    wanted: Numbers,
    soft: Numbers,
    at: Numbers,
    speed: Numbers,
    /// How much the small movements of its own rest, from 0 to 1.
    calm: f32,
    fit: Option<Fit>,
    style: Style,
    turned: [Turned; 2],
}

impl Default for Playing {
    fn default() -> Self {
        let none = [0.0; BODY + 2 * ARM];
        Self {
            now: None,
            since: 0.0,
            quiet: LEFT,
            wanted: none,
            soft: none,
            at: none,
            speed: none,
            calm: 0.0,
            fit: None,
            style: Style::default(),
            turned: Default::default(),
        }
    }
}

fn degrees([x, y, z]: [f32; 3], part: f32) -> Quat {
    let [x, y, z] = [x, y, z].map(|angle| (angle * part).to_radians());
    Quat::from_euler(glam::EulerRot::YXZ, y, x, z)
}

impl Playing {
    pub fn play(&mut self, gesture: Gesture, style: Style) {
        self.style = style;
        self.now = Some(gesture);
        self.since = 0.0;
        self.quiet = 0.0;
    }

    /// Measures the body now, and not when the first gesture begins.
    pub fn prepare(&mut self, model: &Model, rest: &Pose) {
        self.fit.get_or_insert_with(|| Fit::new(model, rest));
    }

    pub fn gesture(&self) -> Option<Gesture> {
        self.now
    }

    pub fn calm(&self) -> f32 {
        self.calm
    }

    /// How much the left arm, the right arm and the head are held, and do not swing freely.
    pub fn held(&self) -> [f32; 3] {
        let [left, right] = [0, 1].map(|arm| self.at[BODY + arm * ARM].clamp(0.0, 1.0));
        [left, right, left.min(right)]
    }

    /// Moves the clock on; before the body's own movements of this moment.
    pub fn step(&mut self, seconds: f32) {
        self.since += seconds;
        if self
            .now
            .is_some_and(|now| self.since >= now.seconds(self.style))
        {
            self.now = None;
        }
        if self.now.is_none() {
            self.quiet += seconds;
        }
        let calm = f32::from(u8::from(self.now.is_some()));
        self.calm += (calm - self.calm) * (1.0 - (-seconds / 0.15).exp());
        if self.quiet >= LEFT {
            let (fit, style) = (self.fit.take(), self.style);
            *self = Self {
                fit,
                style,
                ..Self::default()
            };
        }
    }

    /// Puts the gesture on top of `pose`, which must be updated, and is again afterwards.
    pub fn apply(&mut self, model: &Model, rest: &Pose, pose: &mut Pose, seconds: f32) {
        if self.quiet >= LEFT {
            return;
        }
        let fit = self.fit.take().unwrap_or_else(|| Fit::new(model, rest));
        let mut aim = self.now.map_or_else(Aim::default, |now| {
            gesture::aim(now, self.style, self.since, &fit)
        });
        self.want(&aim, 0..BODY);
        self.follow(0..BODY, seconds);
        let at = Aim::from_numbers(&self.at);
        body(model, rest, pose, &at);
        if self.now == Some(Gesture::Think) && aim.arms[1].level > 0.0 {
            fit.to_chin(pose, &mut aim.arms[1], self.style);
        }
        self.want(&aim, BODY..BODY + 2 * ARM);
        self.follow(BODY..BODY + 2 * ARM, seconds);
        let at = Aim::from_numbers(&self.at);
        let most = TWIST * seconds;
        for ((arm, at), turned) in fit.arms.iter().zip(&at.arms).zip(&mut self.turned) {
            if let Some(arm) = arm {
                arm.reach(model, pose, at, fit.torso(pose), (turned, most));
            }
        }
        pose.update(model);
        self.fit = Some(fit);
    }

    fn want(&mut self, aim: &Aim, range: std::ops::Range<usize>) {
        let new = aim.numbers();
        if range.start < BODY {
            self.wanted[range.clone()].copy_from_slice(&new[range]);
            return;
        }
        for start in [BODY, BODY + ARM] {
            if new[start] <= 0.0 {
                // It goes back from where it is.
                self.wanted[start] = 0.0;
                continue;
            }
            let all = start..start + ARM;
            self.wanted[all.clone()].copy_from_slice(&new[all]);
            let shape = start + 1..start + ARM;
            if self.at[start] < HARDLY {
                self.at[shape.clone()].copy_from_slice(&new[shape.clone()]);
                self.soft[shape.clone()].copy_from_slice(&new[shape.clone()]);
                self.speed[shape].fill(0.0);
            }
            // The same turn can be written in two ways: the nearer one.
            let turn = start + 7..start + 11;
            let pairs = self.soft[turn.clone()]
                .iter()
                .zip(&self.wanted[turn.clone()]);
            if pairs.map(|(a, b)| a * b).sum::<f32>() < 0.0 {
                self.wanted[turn].iter_mut().for_each(|n| *n = -*n);
            }
        }
    }

    fn follow(&mut self, range: std::ops::Range<usize>, seconds: f32) {
        let soft = 1.0 - (-SOFT * seconds).exp();
        let left = (-QUICK * seconds).exp();
        for i in range {
            self.soft[i] += (self.wanted[i] - self.soft[i]) * soft;
            // A spring that never swings on, for any length of a step.
            let off = self.at[i] - self.soft[i];
            let pull = self.speed[i] + QUICK * off;
            self.at[i] = self.soft[i] + (off + pull * seconds) * left;
            self.speed[i] = (self.speed[i] - QUICK * pull * seconds) * left;
        }
    }
}

/// This part of a bow is done by the hips.
const HIPS: f32 = 0.45;

/// Everything but the arms.
pub fn body(model: &Model, rest: &Pose, pose: &mut Pose, aim: &Aim) {
    let mut lean = |bone: &str, by: Quat| {
        if let Some(&node) = model.bones.get(bone) {
            pose.lean(node, by);
        }
    };
    let bow = |part: f32| Quat::from_rotation_x((aim.bow * part).to_radians());
    lean("hips", bow(HIPS));
    lean("spine", bow(0.3) * degrees(aim.back, 0.5));
    lean("chest", bow(0.25) * degrees(aim.back, 0.5));
    let neck = if model.bones.contains_key("neck") {
        0.4
    } else {
        0.0
    };
    lean("neck", degrees(aim.head, neck));
    lean("head", degrees(aim.head, 1.0 - neck));
    for (side, out) in [("left", 1.0), ("right", -1.0)] {
        let rise = |part: f32| Quat::from_rotation_z((aim.rise * out * part).to_radians());
        lean(&format!("{side}Shoulder"), rise(1.0));
        // Arms hang down, whatever the back does.
        lean(&format!("{side}UpperArm"), bow(-1.0) * rise(-1.0));
    }
    if aim.bow.abs() > 1e-3
        && let (Some(&hips), Some(long)) = (model.bones.get("hips"), legs::length(model, rest))
    {
        // The hips go back, or it would fall over.
        let back = 0.16 * aim.bow.to_radians().sin() * long;
        pose.shift(model, hips, Vec3::NEG_Z * back);
        pose.update(model);
        legs::plant(model, rest, pose);
    } else {
        pose.update(model);
    }
}

/// The way from one direction to another, `part` of it done. Arms come up in front of the body
/// and not through it: `ahead` is forward, and how much of it.
pub fn way(from: Vec3, to: Vec3, part: f32, ahead: Vec3) -> Vec3 {
    let turn = Quat::from_rotation_arc(from, to);
    let far = 0.5 - 0.5 * from.dot(to);
    let before = 4.0 * part * (1.0 - part) * far;
    let on = Quat::IDENTITY.slerp(turn, part) * from;
    (on + ahead * before).normalize_or(to)
}
