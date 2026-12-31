//! Moves the character as it is told to, over whatever it does by itself: every bone and
//! face shape that is held goes there smoothly, and back when it is let go.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{PI, TAU};

use glam::{Mat4, Quat};

use crate::glide::{Glide, Stand, Way, comes};
use crate::guard::Guard;
use crate::limbs::Limb;
use crate::model::Model;
use crate::order::{Clip, Key, bones};
use crate::pose::Pose;

#[path = "touched.rs"]
mod touched;
use touched::{Touched, mouth_share, touched};

/// How long letting go takes, in seconds.
const LET_GO: f32 = 0.6;
/// A step takes at least this long, so a motion that starts over always moves on.
const SHORTEST: f32 = 0.01;

#[derive(Clone, Debug)]
struct Player {
    clip: Clip,
    /// The step it is in, and seconds until the next.
    at: usize,
    left: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Drive {
    bones: BTreeMap<usize, Way<Quat>>,
    /// By lower-case name.
    faces: BTreeMap<String, Way<f32>>,
    /// Those of a motion whose mouth makes room for talking.
    giving: BTreeSet<String>,
    stand: Option<Way<Stand>>,
    player: Option<Player>,
    /// Each bone's own turn at the last step, without the guard.
    last: Vec<Quat>,
    /// How each bone lies in the room in the file's pose.
    axes: Vec<Quat>,
    /// Keeps the arms out of the body.
    guard: Guard,
}

impl Drive {
    /// Whether anything is held or moving.
    #[must_use]
    pub fn acts(&self) -> bool {
        self.player.is_some()
            || self.stand.is_some()
            || !self.bones.is_empty()
            || !self.faces.is_empty()
    }

    /// Whether a motion is playing.
    #[must_use]
    pub fn plays(&self) -> bool {
        self.player.is_some()
    }

    /// Whether the foam hammer is in its hand.
    #[must_use]
    pub fn hammer(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|player| player.clip.hammer)
    }

    /// Everything it holds, for a report: bones by number, faces by name.
    pub fn held(&self) -> (Vec<usize>, Vec<String>) {
        let bones = self.bones.iter().filter(|(_, way)| way.to.is_some());
        let faces = self.faces.iter().filter(|(_, way)| way.to.is_some());
        (
            bones.map(|(node, _)| *node).collect(),
            faces.map(|(name, _)| name.clone()).collect(),
        )
    }

    /// Plays `clip`. What a motion before it held, and this one does not, is let go.
    pub fn play(&mut self, model: &Model, clip: Clip) {
        // A pose that is to stay is kept, even when it is not there yet.
        if let Some(old) = self.player.take_if(|old| !old.clip.hold) {
            let new = touched(model, &clip);
            let old = touched(model, &old.clip);
            self.let_go(&old.without(&new), LET_GO);
        }
        self.guard.take(&clip);
        self.player = Some(Player {
            clip,
            at: 0,
            left: 0.0,
        });
        self.begin(model, 0.0);
    }

    /// Ends the motion and lets go of what it held.
    pub fn stop(&mut self, model: &Model) {
        if let Some(player) = self.player.take() {
            self.let_go(&touched(model, &player.clip), LET_GO);
        }
    }

    /// Lets go of everything.
    pub fn release(&mut self) {
        self.player = None;
        let all = Touched {
            bones: self.bones.keys().copied().collect(),
            faces: self.faces.keys().cloned().collect(),
            stand: true,
        };
        self.let_go(&all, LET_GO);
    }

    /// The same, but wings and a tail that were told to stay somewhere do.
    pub fn release_body(&mut self, model: &Model) {
        let passing = self.player.as_ref().filter(|player| !player.clip.hold);
        let passing = passing.map(|player| touched(model, &player.clip).bones);
        let passing = passing.unwrap_or_default();
        let stays = |node: &usize, way: &Way<Quat>| {
            way.to.is_some()
                && !passing.contains(node)
                && Limb::of(&model.nodes[*node].name).is_some()
        };
        let kept = self.bones.iter().filter(|(node, way)| stays(node, way));
        let kept: Vec<_> = kept.map(|(node, way)| (*node, way.clone())).collect();
        self.release();
        self.bones.extend(kept);
    }

    /// Lets go of one bone or face, or `place` for where it stands; false when it holds none
    /// of that name.
    pub fn release_one(&mut self, model: &Model, name: &str) -> bool {
        let mut one = Touched::default();
        if name.eq_ignore_ascii_case("place") {
            one.stand = self.stand.is_some();
        }
        let face = name.to_lowercase();
        if self.faces.contains_key(&face) {
            one.faces.insert(face);
        }
        let nodes = bones(model, name).into_iter();
        one.bones
            .extend(nodes.filter(|node| self.bones.contains_key(node)));
        let found = one.stand || !one.faces.is_empty() || !one.bones.is_empty();
        self.let_go(&one, LET_GO);
        found
    }

    fn let_go(&mut self, what: &Touched, long: f32) {
        for node in &what.bones {
            if let Some(way) = self.bones.get_mut(node) {
                let from = self.last.get(*node).copied().unwrap_or(way.from);
                *way = Way::back(from, long);
            }
        }
        for name in &what.faces {
            if let Some(way) = self.faces.get_mut(name) {
                *way = Way::back(way.now(0.0), long);
            }
        }
        if let Some(way) = self.stand.as_mut().filter(|_| what.stand) {
            let (at, turn) = way.now(Stand::default());
            // After a full turn it already faces the right way.
            let turn = (turn + PI).rem_euclid(TAU) - PI;
            *way = Way::back((at, turn), long);
        }
    }

    /// Moves on. Call it before [`Self::pose`].
    pub fn step(&mut self, model: &Model, seconds: f32) {
        for way in self.bones.values_mut() {
            way.since += seconds;
        }
        for way in self.faces.values_mut() {
            way.since += seconds;
        }
        if let Some(way) = &mut self.stand {
            way.since += seconds;
        }
        self.faces.retain(|_, way| !way.over());
        let bones = &self.bones;
        self.guard.step(model, seconds, |node| {
            bones
                .get(&node)
                .map(|way| way.to.is_none().then(|| way.part()))
        });
        self.stand.take_if(|way| way.over());
        let Some(player) = &mut self.player else {
            return;
        };
        player.left -= seconds;
        while let Some(player) = &mut self.player {
            if player.left > 0.0 {
                break;
            }
            let late = -player.left;
            player.at += 1;
            if player.at >= player.clip.keys.len() {
                if player.clip.repeat {
                    player.at = 0;
                } else {
                    let hold = player.clip.hold;
                    if hold {
                        self.player = None;
                    } else {
                        self.stop(model);
                    }
                    break;
                }
            }
            self.begin(model, late);
        }
    }

    /// Starts the step the motion is at, `late` seconds ago.
    fn begin(&mut self, model: &Model, late: f32) {
        let Some(player) = &mut self.player else {
            return;
        };
        let Some(key) = player.clip.keys.get(player.at).cloned() else {
            self.player = None;
            return;
        };
        player.left = (key.seconds + key.wait).max(SHORTEST) - late;
        let gives_way = player.clip.gives_way;
        // What it goes on to without a stop.
        let next = match player.clip.keys.get(player.at + 1) {
            None if player.clip.repeat => player.clip.keys.first(),
            next => next,
        };
        let flows = key.gentle && key.wait <= 0.0 && !player.clip.halts;
        let next = next.filter(|next| flows && next.gentle && next.seconds > SHORTEST);
        let next = next.cloned();
        self.aim(model, (&key, next.as_ref()), late, gives_way);
    }

    fn aim(
        &mut self,
        model: &Model,
        (key, next): (&Key, Option<&Key>),
        late: f32,
        gives_way: bool,
    ) {
        if self.axes.len() != model.nodes.len() {
            let rest = Pose::rest(model);
            let turn = |at: &Mat4| at.to_scale_rotation_translation().1;
            self.axes = rest.world.iter().map(turn).collect();
        }
        for (name, turn) in &key.bones {
            let after = next.and_then(|next| next.bones.iter().find(|(known, _)| known == name));
            for node in bones(model, name) {
                let (rest, axes) = (model.nodes[node].rest.rotation, self.axes[node]);
                let own = |turn: Quat| (rest * axes.inverse() * turn * axes).normalize();
                let old = self.bones.get(&node).filter(|way| way.to.is_some());
                let from = match old {
                    Some(way) => way.now(rest),
                    None => self.last.get(node).copied().unwrap_or(rest),
                };
                let after = after.map(|(_, turn)| own(*turn));
                let way = key.way(old, from, own(*turn), (after, next), late);
                self.bones.insert(node, way);
            }
        }
        for (name, strength) in &key.faces {
            let after = next.and_then(|next| next.faces.iter().find(|(known, _)| known == name));
            let after = after.map(|(_, strength)| *strength);
            let name = name.to_lowercase();
            let old = self.faces.get(&name);
            let from = old.map_or(0.0, |way| way.now(0.0));
            let way = key.way(old, from, *strength, (after, next), late);
            if gives_way {
                self.giving.insert(name.clone());
            } else {
                self.giving.remove(&name);
            }
            self.faces.insert(name, way);
        }
        if key.place.is_some() || key.turn.is_some() {
            let old = self.stand.as_ref();
            let from = old.map_or(Stand::default(), |way| way.now(Stand::default()));
            let to = old.and_then(|way| way.to).unwrap_or_default();
            let to = (key.place.unwrap_or(to.0), key.turn.unwrap_or(to.1));
            let after = next.filter(|next| next.place.is_some() || next.turn.is_some());
            let after = after.map(|next| (next.place.unwrap_or(to.0), next.turn.unwrap_or(to.1)));
            self.stand = Some(key.way(old, from, to, (after, next), late));
        }
    }

    /// Puts the held bones in `pose`; `world` stays until the pose is updated.
    pub(crate) fn pose(&mut self, model: &Model, pose: &mut Pose) {
        for (node, way) in &self.bones {
            let own = pose.local[*node].rotation;
            pose.local[*node].rotation = way.now(own);
        }
        self.bones.retain(|_, way| !way.over());
        self.guard.apply(model, pose);
    }

    /// The same for the finished pose, over helper bones, hair and eyes. `held` is what
    /// [`Self::pose`] made of it.
    pub(crate) fn finish(&mut self, model: &Model, held: &[(usize, Quat)], pose: &mut Pose) {
        if !held.is_empty() {
            for (node, turn) in held {
                pose.local[*node].rotation = *turn;
            }
            pose.place(model);
        }
        self.last.clear();
        self.last.extend(pose.local.iter().map(|at| at.rotation));
        // What the guard adds it adds again.
        for (node, own) in &self.guard.own {
            self.last[*node] = *own;
        }
    }

    /// The bones it holds, as they are in `pose`.
    pub(crate) fn turns(&self, pose: &Pose) -> Vec<(usize, Quat)> {
        let nodes = self.bones.keys();
        nodes
            .map(|node| (*node, pose.local[*node].rotation))
            .collect()
    }

    /// Puts the held faces among `faces`, in the place of what those said. `talking`: how much
    /// of the mouth is needed for that, from 0 to 1.
    pub(crate) fn faces(&self, faces: &mut Vec<(String, f32)>, talking: f32) {
        for (name, way) in &self.faces {
            let mut own = 0.0;
            faces.retain(|(known, strength)| {
                let same = known.eq_ignore_ascii_case(name);
                if same {
                    own = *strength;
                }
                !same
            });
            let mut now = way.now(own);
            if self.giving.contains(name) {
                now *= 1.0 - talking * mouth_share(name);
            }
            if now > 0.0 {
                faces.push((name.clone(), now));
            }
        }
    }

    /// Whether it holds the face called `name` (lower case).
    pub(crate) fn has_face(&self, name: &str) -> bool {
        self.faces.contains_key(name)
    }

    /// Where the whole character stands.
    #[must_use]
    pub fn stands(&self) -> Mat4 {
        let way = self.stand.as_ref();
        let (at, turn) = way.map_or(Stand::default(), |way| way.now(Stand::default()));
        Mat4::from_translation(at) * Mat4::from_rotation_y(turn)
    }
}

impl Key {
    /// The way to `to` from `from`, which `old` came to; `after` is where the next step goes.
    fn way<T: Glide>(
        &self,
        old: Option<&Way<T>>,
        from: T,
        to: T,
        (after, next): (Option<T>, Option<&Self>),
        late: f32,
    ) -> Way<T> {
        let old = old.filter(|old| self.gentle && old.done());
        let after = after.zip(next).filter(|_| self.seconds > SHORTEST);
        Way {
            from,
            to: Some(to),
            leaves: old.and_then(|old| old.goes_on(self.seconds)),
            comes: after
                .map(|(to_come, next)| comes(from, to, to_come, [self.seconds, next.seconds])),
            since: late,
            long: self.seconds,
            gentle: self.gentle,
        }
    }
}
