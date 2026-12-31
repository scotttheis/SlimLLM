//! What a motion moves, and what of it makes room for talking.

use std::collections::BTreeSet;

use crate::model::Model;
use crate::order::{Clip, bones};

/// What a motion moves.
#[derive(Default)]
pub struct Touched {
    pub bones: BTreeSet<usize>,
    pub faces: BTreeSet<String>,
    pub stand: bool,
}

impl Touched {
    pub fn without(&self, other: &Self) -> Self {
        Self {
            bones: &self.bones - &other.bones,
            faces: &self.faces - &other.faces,
            stand: self.stand && !other.stand,
        }
    }
}

pub fn touched(model: &Model, clip: &Clip) -> Touched {
    let mut all = Touched::default();
    let names: BTreeSet<&str> = clip
        .keys
        .iter()
        .flat_map(|key| key.bones.iter().map(|(name, _)| name.as_str()))
        .collect();
    all.bones = names.iter().flat_map(|name| bones(model, name)).collect();
    for key in &clip.keys {
        all.faces
            .extend(key.faces.iter().map(|(name, _)| name.to_lowercase()));
        all.stand |= key.place.is_some() || key.turn.is_some();
    }
    all
}

/// How much of a face goes while it talks: a smile stays in part, or it would look cold.
pub fn mouth_share(face: &str) -> f32 {
    let starts = |all: &[&str]| all.iter().any(|start| face.starts_with(start));
    if starts(&["mouthsmile", "mouthdimple", "mouthfrown"]) {
        0.5
    } else if starts(&["mouth", "jaw", "tongue", "lipbite"])
        || ["aa", "ih", "ou", "ee", "oh"].contains(&face)
    {
        1.0
    } else {
        0.0
    }
}
