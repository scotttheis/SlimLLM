//! The character from one picture to the next: moves on at a steady pace, however often the
//! window is drawn, and works out what its eyes follow.

use std::collections::BTreeSet;
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{Pos2, Rect};
use slimllm_avatar::glam::Vec3;
use slimllm_avatar::look::Look;
use slimllm_avatar::speech::{Cue, Mouth};
use slimllm_avatar::{
    FlatFeet, Gesture, Idle, Material, Model, Mood, Pose, Style, Texture, Travel, face_weights,
    faces, painted, redness,
};

/// Between two pictures: 30 a second.
pub const STEP: Duration = Duration::from_millis(33);
/// A picture may come this much early; waiting for the next one would halve the pace.
const EARLY: Duration = Duration::from_millis(4);
/// After this long without moving, the mouse is no longer interesting: the eyes go back to
/// the viewer.
const BORED: Duration = Duration::from_secs(5);

/// A held face `sound:M` is the mouth of that sound, for pictures.
const SOUND: &str = "sound:";

pub struct Alive {
    pub idle: Idle,
    /// How it was told to look; change it with `set_look`.
    pub look: Look,
    /// Parts that are not drawn, and pictures from outside its file: `look`'s.
    pub hidden: Arc<BTreeSet<usize>>,
    /// The foam hammer is in its hand.
    hammer: bool,
    pub extra: Arc<Vec<Arc<Texture>>>,
    stepped: Option<Instant>,
    pub pose: Arc<Pose>,
    /// The pose before the feet are tipped level for flat shoes.
    plain: Arc<Pose>,
    feet: Option<FlatFeet>,
    pub weights: Arc<Vec<Vec<f32>>>,
    /// Materials the face changes, as they look now.
    pub paints: Arc<Vec<(usize, Material)>>,
    /// How red the cheeks and the face are.
    pub red: [f32; 2],
    /// The faces `weights` was made from.
    faces: Vec<(String, f32)>,
    /// A face to hold; it does not blink then.
    held: Option<String>,
    /// The mouth is not at rest.
    talking: bool,
}

impl Alive {
    pub fn new(model: &Model, pose: Pose, held: Option<String>) -> Self {
        // Not the same blinks every time the app opens.
        let mut idle = Idle::new(pose.clone(), RandomState::new().hash_one(0));
        idle.prepare(model);
        let mut alive = Self {
            idle,
            look: Look::default(),
            hidden: Arc::new(unseen(model, &Look::default(), false)),
            hammer: false,
            extra: Arc::default(),
            stepped: None,
            plain: Arc::new(pose.clone()),
            feet: None,
            pose: Arc::new(pose),
            weights: Arc::default(),
            paints: Arc::default(),
            red: [0.0; 2],
            faces: Vec::new(),
            held,
            talking: false,
        };
        alive.set_faces(model, Vec::new());
        alive.weights = Arc::new(face_weights(model, &alive.faces));
        alive
    }

    /// Seconds it has been moving, for pictures that move by themselves.
    pub fn clock(&self) -> f32 {
        self.idle.clock()
    }

    pub fn play(&mut self, gesture: Gesture, style: Style) {
        self.idle.play(gesture, style);
    }

    pub fn gesture(&self) -> Option<Gesture> {
        self.idle.gesture()
    }

    /// Shows this mood on its face, unless a face is held. The same one again changes nothing,
    /// so it may be called for every picture; `Finished` and `Error` go by themselves.
    pub fn set_mood(&mut self, mood: Mood) {
        if self.held.is_none() {
            self.idle.set_mood(mood);
        }
    }

    /// It was moved over the picture or turned: it feels that from the next step on.
    pub fn push(&mut self, by: Travel) {
        self.idle.push(by);
    }

    /// Moves on if it is time to, with the eyes towards `target` and the mouth saying `lips`.
    /// Returns how long until the next time.
    pub fn step(&mut self, model: &Model, now: Instant, target: Vec3, lips: &[Cue]) -> Duration {
        let since = self.stepped.map_or(STEP, |last| now - last);
        if since + EARLY < STEP {
            return STEP - since;
        }
        self.stepped = Some(now);
        self.moved(model, since.as_secs_f32(), target, lips);
        STEP
    }

    pub fn set_look(&mut self, model: &Model, look: Look) {
        self.hidden = Arc::new(unseen(model, &look, self.hammer));
        self.extra = Arc::new(look.extra().to_vec());
        self.idle.wear(model, look.outfit());
        self.look = look;
        self.paints = Arc::new(painted(model, &self.look, &self.faces));
    }

    /// Flat shoes are on, or off again.
    pub fn set_feet(&mut self, model: &Model, feet: Option<FlatFeet>) {
        self.feet = feet;
        self.pose = stood(model, self.feet.as_ref(), &self.plain);
    }

    /// Lets so many seconds pass at once.
    pub fn skip(&mut self, model: &Model, seconds: f32, target: Vec3) {
        let step = STEP.as_secs_f32();
        for _ in 0..(seconds / step) as usize {
            self.moved(model, step, target, &[]);
        }
        self.stepped = None;
    }

    /// Stays as it is, but not with its eyes half shut, its mouth open or a mood that
    /// would never end.
    pub fn hold(&mut self, model: &Model, target: Vec3) {
        self.stepped = None;
        if self.idle.lids() > 0.0 || self.talking || self.idle.moody() {
            self.idle.open_eyes();
            self.idle.plain_face();
            self.moved(model, 0.0, target, &[]);
        }
    }

    fn moved(&mut self, model: &Model, seconds: f32, target: Vec3, lips: &[Cue]) {
        self.idle.talk(!lips.is_empty());
        let (pose, mut faces) = self.idle.step(model, seconds, target);
        let mut mouth = if self.idle.switches.lip_sync() {
            Mouth::now(lips).faces(model)
        } else {
            Vec::new()
        };
        self.talking = !mouth.is_empty();
        if self.idle.drive.hammer() != self.hammer {
            self.hammer = !self.hammer;
            self.hidden = Arc::new(unseen(model, &self.look, self.hammer));
        }
        let held = self.held.iter().map(|held| (held.clone(), 1.0));
        let shown: Vec<_> = faces.iter().cloned().chain(held).collect();
        let room = faces::room(model, &shown).mouth;
        for (_, strength) in &mut mouth {
            *strength *= room;
        }
        faces.extend(mouth);
        self.plain = Arc::new(pose);
        self.pose = stood(model, self.feet.as_ref(), &self.plain);
        self.set_faces(model, faces);
    }

    fn set_faces(&mut self, model: &Model, mut faces: Vec<(String, f32)>) {
        if let Some(held) = &self.held {
            faces.retain(|(name, _)| !name.starts_with("blink"));
            match held.strip_prefix(SOUND).and_then(Cue::held) {
                Some(cue) => faces.extend(Mouth::now(&[cue]).faces(model)),
                None => faces.push((held.clone(), 1.0)),
            }
        }
        if faces != self.faces {
            self.weights = Arc::new(face_weights(model, &faces));
            self.red = redness(&faces);
            self.paints = Arc::new(painted(model, &self.look, &faces));
            self.faces = faces;
        }
    }
}

fn stood(model: &Model, feet: Option<&FlatFeet>, plain: &Arc<Pose>) -> Arc<Pose> {
    let Some(feet) = feet else {
        return Arc::clone(plain);
    };
    let mut pose = Pose::clone(plain);
    feet.apply(model, &mut pose);
    Arc::new(pose)
}

/// The parts that are not drawn: what was hidden, and the hammer when it is not used.
fn unseen(model: &Model, look: &Look, hammer: bool) -> BTreeSet<usize> {
    let mut hidden = look.hidden().clone();
    let props = (0..model.parts.len()).filter(|at| model.parts[*at].prop);
    if hammer {
        props.for_each(|at| {
            hidden.remove(&at);
        });
    } else {
        hidden.extend(props);
    }
    hidden
}

/// The mouse, for as long as it is worth looking at.
#[derive(Default)]
pub struct Mouse(Option<(Pos2, Instant)>);

impl Mouse {
    /// Where to look, from -1 to 1 across `stage` and from bottom to top (further out beside
    /// it); `None` for the viewer. `at` is the pointer, if it is over the window.
    pub fn follow(&mut self, at: Option<Pos2>, stage: Rect, now: Instant) -> Option<[f32; 2]> {
        let at = at?;
        let since = match self.0 {
            Some((before, since)) if before == at => since,
            _ => now,
        };
        self.0 = Some((at, since));
        let from = (at - stage.center()) / (stage.size() * 0.5);
        (now - since < BORED).then_some([from.x, -from.y])
    }
}

#[cfg(test)]
#[path = "avatar_alive_tests.rs"]
mod tests;
