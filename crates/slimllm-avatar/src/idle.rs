//! What a character does by itself: it moves as a living body does, blinks, and its eyes follow
//! a point.

use glam::{EulerRot, Quat, Vec3};

use crate::carry::Carry;
use crate::drive::Drive;
use crate::faces;
use crate::gesture::{Gesture, Style};
use crate::living::{Chance, Living};
use crate::lookat;
use crate::model::Model;
use crate::mood::{Mood, Moods};
use crate::playing::Playing;
use crate::pose::Pose;
use crate::soft::{self, Soft};
use crate::spring::{Swing, Travel};
use crate::switches::Switches;

/// Between two blinks, in seconds.
const BLINK_EVERY: std::ops::Range<f32> = 2.0..6.0;
/// Eyes shut faster than they open.
const SHUT: f32 = 0.07;
const CLOSED: f32 = 0.03;
const OPEN: f32 = 0.14;
/// After a face that kept the eyes from blinking, the first blink waits this long.
const AGAIN: f32 = 0.3;
/// Eyes are nearly there after this many seconds.
const GLANCE: f32 = 0.07;
/// Eyes do not try to look at what is behind the head.
const BEHIND: f32 = 100.0;
/// A longer gap than this (a hidden window, a pause) is not caught up with.
const LONGEST: f32 = 0.1;

/// The character's own small movements, from one moment to the next.
#[derive(Clone, Debug)]
pub struct Idle {
    /// The pose it moves around.
    rest: Pose,
    living: Living,
    /// Voice is speaking for it.
    talking: bool,
    /// Seconds until the next blink; below zero it is blinking.
    blink: f32,
    chance: Chance,
    /// Where the eyes look, in degrees to its left and down.
    gaze: [f32; 2],
    /// Being moved around.
    carry: Carry,
    playing: Playing,
    moods: Moods,
    /// Hair and cloth.
    swing: Swing,
    /// Chest, seat and belly.
    soft: Soft,
    /// What it was told to do.
    pub drive: Drive,
    pub switches: Switches,
}

impl Idle {
    /// `seed`: any number; another one blinks at other moments.
    #[must_use]
    pub fn new(rest: Pose, seed: u64) -> Self {
        let mut idle = Self {
            rest,
            living: Living::new(seed),
            talking: false,
            blink: 0.0,
            chance: Chance(seed),
            gaze: [0.0; 2],
            carry: Carry::default(),
            playing: Playing::default(),
            moods: Moods::default(),
            swing: Swing::default(),
            soft: Soft::default(),
            drive: Drive::default(),
            switches: Switches::default(),
        };
        idle.blink = idle.chance.within(BLINK_EVERY);
        idle
    }

    /// Seconds it has been moving.
    #[must_use]
    pub fn clock(&self) -> f32 {
        self.living.clock()
    }

    /// The whole character was moved or turned; the next steps show how that feels.
    pub fn push(&mut self, by: Travel) {
        self.carry.push(by);
    }

    /// The outfit that is on: only its cloth sways.
    pub fn wear(&mut self, model: &Model, outfit: Option<usize>) {
        self.swing.wear(model, outfit);
    }

    /// Ends a blink at once.
    pub fn open_eyes(&mut self) {
        if self.blink < 0.0 {
            self.blink = self.chance.within(BLINK_EVERY);
        }
    }

    /// Whether it is talking now: it moves a little more then.
    pub fn talk(&mut self, talking: bool) {
        self.talking = talking;
    }

    /// Shows this mood from now on; `Finished` and `Error` go by themselves. The same one
    /// again changes nothing, so it may be called for every picture.
    pub fn set_mood(&mut self, mood: Mood) {
        self.moods.set(mood);
    }

    /// Whether a mood is on its face.
    #[must_use]
    pub fn moody(&self) -> bool {
        self.moods.shows()
    }

    /// Takes the mood off its face at once; thinking and answering come back with later steps.
    pub fn plain_face(&mut self) {
        self.moods.clear();
    }

    /// Does this once; from whatever it is doing now it goes there smoothly.
    pub fn play(&mut self, gesture: Gesture, style: Style) {
        self.playing.play(gesture, style);
    }

    /// Works out what gestures need to know of this body. Takes a moment: call it where that
    /// does not matter, or the first gesture does it.
    pub fn prepare(&mut self, model: &Model) {
        self.playing.prepare(model, &self.rest);
    }

    /// Stands like this from now on.
    pub fn stand(&mut self, model: &Model, rest: Pose) {
        self.rest = rest;
        self.playing = Playing::default();
        self.prepare(model);
    }

    /// The gesture it is doing.
    #[must_use]
    pub fn gesture(&self) -> Option<Gesture> {
        self.playing.gesture()
    }

    /// How far the eyes are shut, from 0 to 1.
    #[must_use]
    pub fn lids(&self) -> f32 {
        let since = -self.blink;
        if since <= 0.0 {
            0.0
        } else if since < SHUT {
            since / SHUT
        } else if since < SHUT + CLOSED {
            1.0
        } else {
            (1.0 - (since - SHUT - CLOSED) / OPEN).max(0.0)
        }
    }

    /// Moves on by `seconds`, with the eyes towards `target` (a place in the room). Returns
    /// the pose, and the faces that go with it.
    pub fn step(
        &mut self,
        model: &Model,
        seconds: f32,
        target: Vec3,
    ) -> (Pose, Vec<(String, f32)>) {
        let seconds = seconds.clamp(0.0, LONGEST);
        self.blink -= seconds;
        if -self.blink > SHUT + CLOSED + OPEN {
            self.blink = self.chance.within(BLINK_EVERY);
        }
        self.moods.step(seconds, self.talking, self.lids() > 0.0);
        self.drive.step(model, seconds);
        let on = self.switches;
        let mut faces = if on.moods() {
            self.moods.faces(model)
        } else {
            Vec::new()
        };
        self.drive.faces(&mut faces, self.moods.yielded());
        let room = faces::room(model, &faces);
        if room.blink == 0.0 && self.blink >= 0.0 {
            // Or the face could go in the middle of a blink, and the eyes jump shut.
            self.blink = self.blink.max(AGAIN);
        }
        let travel = self.carry.step(seconds);
        let ahead = |angles: [f32; 2]| {
            if angles[0].abs() > BEHIND {
                [0.0; 2]
            } else {
                angles
            }
        };
        // The character itself stands still; what it looks at moves around it.
        let target = self.drive.stands().inverse().transform_point3(target);
        let mut look = ahead(lookat::angles(model, &self.rest, &self.rest, target));
        if !on.eyes() {
            look = [0.0; 2];
        }
        self.playing.step(seconds);
        self.living.calm(self.playing.calm());
        (self.living.breathes, self.living.sways) = (on.breathing(), on.swaying());
        self.living.step(seconds, look, self.talking);
        let mut pose = self.living.body(model, &self.rest);
        if on.moods() {
            self.ponder(model, &mut pose);
        }
        self.playing.apply(model, &self.rest, &mut pose, seconds);
        self.carry.apply(model, &mut pose, self.playing.held());
        self.drive.pose(model, &mut pose);
        let held = self.drive.turns(&pose);
        pose.update(model);
        let (air, weight) = self.living.soft();
        let moment = soft::Moment {
            seconds,
            stands: self.drive.stands(),
            air,
            weight,
            clock: self.living.clock(),
            swings: on.hair(),
            sways: on.swaying(),
        };
        self.soft.step(model, &mut pose, &moment);
        if on.hair() {
            self.swing.step(model, &mut pose, seconds, travel);
        }
        let wanted = ahead(lookat::angles(model, &self.rest, &pose, target));
        let free = if on.eyes() {
            1.0 - self.living.away()
        } else {
            0.0
        };
        let wanted = wanted.map(|angle| angle * free);
        let nearer = 1.0 - (-seconds / GLANCE).exp();
        for (now, wanted) in self.gaze.iter_mut().zip(wanted) {
            *now += (wanted - *now) * nearer;
        }
        let gaze = if on.moods() {
            self.moods.gaze(&model.look_at, self.gaze)
        } else {
            self.gaze
        };
        let gaze = gaze.map(|angle| angle * room.look);
        faces.extend(lookat::apply(model, &self.rest, &mut pose, gaze));
        let lids = self.lids() * room.blink;
        if lids > 0.0 && on.blinking() {
            // One eye at a time, for files without a face for both.
            let both = model.expression("blink").is_some();
            let names: &[&str] = if both {
                &["blink"]
            } else {
                &["blinkLeft", "blinkRight"]
            };
            let free = names
                .iter()
                .filter(|name| !self.drive.has_face(&name.to_lowercase()));
            faces.extend(free.map(|name| ((*name).to_owned(), lids)));
        }
        self.drive.finish(model, &held, &mut pose);
        let stands = self.drive.stands();
        for at in &mut pose.world {
            *at = stands * *at;
        }
        (pose, faces)
    }

    /// Holds the head as someone does who is thinking.
    fn ponder(&self, model: &Model, pose: &mut Pose) {
        let turn = self.moods.head().map(f32::to_radians);
        if turn == [0.0; 3] {
            return;
        }
        for (bone, part) in [("neck", 0.4), ("head", 0.6)] {
            if let Some(&node) = model.bones.get(bone) {
                let [x, y, z] = turn.map(|angle| angle * part);
                pose.lean(node, Quat::from_euler(EulerRot::YXZ, y, x, z));
            }
        }
        pose.update(model);
    }
}
