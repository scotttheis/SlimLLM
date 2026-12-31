//! A face no file has: the lower lip drawn in under the upper teeth. The shapes of face
//! tracking only roll it a little.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;

use crate::look::part_name;
use crate::model::{Expression, Model, Morph};

/// The name of the face.
pub const BITE: &str = "lipBite";
/// These are measured in the width of the lip: how far its edge goes in where no teeth are
/// found, how far behind the teeth otherwise, and how far at most.
const IN: f32 = 0.3;
const BEHIND: f32 = 0.06;
const MOST: f32 = 0.6;
/// Up to the teeth, and the middle of the upper lip off them.
const UP: f32 = 0.11;
const RAISE: f32 = 0.09;
/// How far from its middle this goes, aside and to the chin or the nose.
const WIDE: f32 = 0.6;
const HIGH: f32 = 0.6;
/// This much of that is the red of the lip.
const LIP: f32 = 0.4;
/// The lip is pressed to this much of its thickness.
const FLAT: f32 = 0.3;
/// Points the file's own faces move less than this much of the most are the lip's border.
const LITTLE: f32 = 0.12;

/// 1 at 0, and gently down to 0 at 1.
fn soft(far: f32) -> f32 {
    let part = (1.0 - far).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// How much each point of one lip goes along with it, from 0 to 1: by part and point.
type Lip = BTreeMap<(usize, u32), f32>;

/// The lip that these two faces, its left and its right half, move in the mesh of `node`.
fn lip(model: &Model, node: usize, names: [&str; 2]) -> Lip {
    let mut moved: BTreeMap<(usize, u32), Vec3> = BTreeMap::new();
    let faces = names.iter().filter_map(|name| model.face(name));
    let binds = faces.flat_map(|face| &face.morphs);
    for &(_, shape, weight) in binds.filter(|bind| bind.0 == node) {
        for (at, part) in model.parts.iter().enumerate() {
            if part.node != node {
                continue;
            }
            for (point, by, _) in part.morphs.get(shape).into_iter().flat_map(|m| &m.moves) {
                *moved.entry((at, *point)).or_default() += *by * weight;
            }
        }
    }
    let most = moved.values().map(|by| by.length()).fold(0.0, f32::max);
    let part = |by: Vec3| by.length() / most.max(1e-5);
    moved.into_iter().map(|(at, by)| (at, part(by))).collect()
}

/// Gives a character with the face-tracking shapes the face [`BITE`].
pub fn add(model: &mut Model) {
    let [lower, upper] = [
        ["mouthLowerDownLeft", "mouthLowerDownRight"],
        ["mouthUpperUpLeft", "mouthUpperUpRight"],
    ];
    if model.face(BITE).is_some() || lower.iter().any(|name| model.face(name).is_none()) {
        return;
    }
    let faces = lower.iter().filter_map(|name| model.face(name));
    let nodes: BTreeSet<usize> = faces.flat_map(|f| &f.morphs).map(|bind| bind.0).collect();
    let mut bite = Expression {
        name: BITE.into(),
        ..Expression::default()
    };
    for node in nodes {
        // What goes down when the lower teeth show is the lower lip, and the skin around it.
        let Some(moves) = moves(model, &lip(model, node, lower), &lip(model, node, upper)) else {
            continue;
        };
        let parts = || model.parts.iter().filter(|part| part.node == node);
        let next = parts().map(|part| part.morphs.len()).max().unwrap_or(0);
        for (at, part) in model.parts.iter_mut().enumerate() {
            if part.node == node {
                let own = moves.iter().filter(|(place, _)| place.0 == at);
                let moves = own.map(|(place, by)| (place.1, *by, Vec3::ZERO)).collect();
                part.morphs.resize_with(next, Morph::default);
                part.morphs.push(Morph { moves });
            }
        }
        bite.morphs.push((node, next, 1.0));
    }
    if !bite.morphs.is_empty() {
        model.shapes.push(bite);
    }
}

fn moves(model: &Model, lower: &Lip, upper: &Lip) -> Option<BTreeMap<(usize, u32), Vec3>> {
    let ahead = if model.faces_away {
        Vec3::NEG_Z
    } else {
        Vec3::Z
    };
    let front = |at: Vec3| at.dot(ahead);
    let place = |(part, point): &(usize, u32)| model.parts[*part].positions[*point as usize];
    let sides = lower.iter().filter(|(_, much)| **much > 0.4);
    let (left, right) = sides.fold((f32::MAX, f32::MIN), |(left, right), (point, _)| {
        let x = place(point).x;
        (left.min(x), right.max(x))
    });
    let (wide, middle) = (right - left, (left + right) / 2.0);
    if wide < 1e-3 {
        return None;
    }
    let near = |at: &Vec3| (at.x - middle).abs() < 0.15 * wide;
    // Only its middle: the corners of a mouth may lie higher.
    let red = lower.iter().filter(|(_, much)| **much > LITTLE);
    let (mut edge, mut outside) = (f32::MIN, f32::MIN);
    for at in red.map(|(point, _)| place(point)).filter(near) {
        (edge, outside) = (edge.max(at.y), outside.max(front(at)));
    }
    let teeth = (0..model.parts.len()).filter(|part| {
        let name = part_name(model, *part).to_lowercase();
        ["teeth", "tooth"].iter().any(|own| name.contains(own))
    });
    let teeth = teeth.flat_map(|part| &model.parts[part].positions);
    let teeth = teeth.filter(|at| near(at) && (-0.2..0.02).contains(&((at.y - edge) / wide)));
    let teeth = teeth.map(|at| front(*at)).reduce(f32::max);

    let aside = |at: Vec3| soft(((at.x - middle) / (WIDE * wide)).abs());
    let mut moves = BTreeMap::new();
    for (point, much) in lower {
        let at = place(point);
        let down = ((edge - at.y) / (HIGH * wide)).max(0.0);
        let chin = soft((down - LIP).max(0.0) / (1.0 - LIP));
        let much = aside(at) * chin * (much / LITTLE).min(1.0);
        let back = teeth.map_or(IN * wide, |teeth| {
            // Its edge goes behind the upper teeth, the rest stays before the lower ones, and
            // what is outside stays outside.
            let behind = BEHIND * wide * (2.0 * soft(down / LIP) - 1.0);
            let deep = FLAT * (outside - front(at));
            front(at) - (teeth - behind - deep)
        });
        let by = Vec3::Y * (UP * wide) - ahead * back.clamp(0.0, MOST * wide);
        moves.insert(*point, by * much);
    }
    for (point, much) in upper {
        let at = place(point);
        let nose = soft(((at.y - edge) / (HIGH * wide)).max(0.0));
        let much = aside(at) * nose * (much / LITTLE).min(1.0);
        *moves.entry(*point).or_default() += Vec3::Y * (RAISE * wide * much);
    }
    moves.retain(|_, by| *by != Vec3::ZERO);
    Some(moves)
}
