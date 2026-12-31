//! Faces that share the eyes and the mouth: how much one leaves to the blink, the talking
//! mouth and the gaze (`overrideBlink`, `overrideMouth` and `overrideLookAt` of VRM 1.0).

use std::collections::HashMap;

use glam::Vec3;

use crate::model::{Expression, Model, Override};

/// The faces that are moods; the others are the blink, the mouth and the gaze themselves.
const MOODS: [&str; 5] = ["happy", "angry", "sad", "relaxed", "surprised"];
/// A face that does less than this much of a blink or an open mouth is no trouble.
const LITTLE: f32 = 0.1;

/// What faces leave of the blink, the mouth and the gaze: 1 is all, 0 nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub blink: f32,
    pub mouth: f32,
    pub look: f32,
}

impl Override {
    /// How much a face of this strength takes away.
    fn takes(self, strength: f32) -> f32 {
        match self {
            Self::Unsaid | Self::None => 0.0,
            Self::Block => f32::from(u8::from(strength > 0.0)),
            Self::Blend(share) => share * strength,
        }
    }

    /// How much it takes away at its strongest.
    pub(crate) fn most(self) -> f32 {
        self.takes(1.0)
    }
}

impl Expression {
    /// How strong it is shown when asked for `strength`.
    pub(crate) fn shown(&self, strength: f32) -> f32 {
        if self.binary {
            f32::from(u8::from(strength > 0.5))
        } else {
            strength.clamp(0.0, 1.0)
        }
    }
}

/// What `faces` leave to the blink, the mouth and the gaze. These three do not count
/// themselves: a blink does not stop the mouth.
#[must_use]
pub fn room(model: &Model, faces: &[(String, f32)]) -> Room {
    let mut taken = [0.0; 3];
    for (name, strength) in faces {
        if ["blink", "look"].iter().any(|own| name.starts_with(own)) {
            continue;
        }
        let Some(face) = model.expression(name) else {
            continue;
        };
        let strength = face.shown(*strength);
        for (taken, rule) in taken.iter_mut().zip([face.blink, face.mouth, face.look]) {
            *taken += rule.takes(strength);
        }
    }
    let [blink, mouth, look] = taken.map(|taken| (1.0 - taken).max(0.0));
    Room { blink, mouth, look }
}

type Moves = HashMap<(usize, u32), Vec3>;

/// Where the faces together put the points: part and point to its move.
fn moves(model: &Model, names: &[&str]) -> Moves {
    let mut all = Moves::new();
    let faces = names.iter().filter_map(|name| model.expression(name));
    for &(node, shape, weight) in faces.flat_map(|face| &face.morphs) {
        for (at, part) in model.parts.iter().enumerate() {
            if part.node != node {
                continue;
            }
            for (point, by, _) in part.morphs.get(shape).into_iter().flat_map(|m| &m.moves) {
                *all.entry((at, *point)).or_default() += *by * weight;
            }
        }
    }
    all
}

/// How much of what `whole` does `face` does already, from 0 to 1.
fn share(face: &Moves, whole: &Moves) -> f32 {
    let size: f32 = whole.values().map(|by| by.length_squared()).sum();
    if size <= 0.0 {
        return 0.0;
    }
    let same = whole
        .iter()
        .filter_map(|(point, by)| Some(face.get(point)?.dot(*by)));
    (same.sum::<f32>() / size).clamp(0.0, 1.0)
}

/// Older files do not say what a mood leaves to the blink and the mouth, so its shape tells:
/// one that shuts the eyes halfway leaves half of a blink.
pub(crate) fn guess(model: &mut Model) {
    let unsaid = |face: &Expression| {
        MOODS.contains(&face.name.as_str())
            && (face.blink == Override::Unsaid || face.mouth == Override::Unsaid)
    };
    if !model.expressions.iter().any(unsaid) {
        return;
    }
    let first = |ways: [&'static [&'static str]; 2]| {
        let found = ways.map(|names| moves(model, names));
        found.into_iter().find(|moves| !moves.is_empty())
    };
    let shut = first([&["blink"], &["blinkLeft", "blinkRight"]]).unwrap_or_default();
    let open = first([&["aa"], &["jawOpen"]]).unwrap_or_default();
    let rule = |face: &Moves, whole: &Moves| match share(face, whole) {
        little if little < LITTLE => Override::None,
        much => Override::Blend(much),
    };
    let found: Vec<_> = model
        .expressions
        .iter()
        .map(|face| {
            unsaid(face).then(|| {
                let face = moves(model, &[&face.name]);
                (rule(&face, &shut), rule(&face, &open))
            })
        })
        .collect();
    for (face, found) in model.expressions.iter_mut().zip(found) {
        let Some((blink, mouth)) = found else {
            continue;
        };
        if face.blink == Override::Unsaid {
            face.blink = blink;
        }
        if face.mouth == Override::Unsaid {
            face.mouth = mouth;
        }
    }
}
