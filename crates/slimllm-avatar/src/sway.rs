//! Cloth that an outfit lets swing: its bones named `sway_...`, in chains. They swing as the
//! hair and cloth of the character's own file do ([`crate::spring`]), while the outfit is worn.

use std::collections::BTreeMap;

use glam::Vec3;

use crate::model::Model;
use crate::pose::Pose;
use crate::spring::{Joint, Lies};
use crate::spring_read::loosen;

const START: &str = "sway_";

/// How a chain swings, in the words and numbers of `VRMC_springBone`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    pub stiffness: f32,
    pub gravity: f32,
    pub drag: f32,
    pub radius: f32,
}

impl Default for Sway {
    fn default() -> Self {
        Self {
            stiffness: 1.0,
            gravity: 0.15,
            drag: 0.5,
            radius: 0.006,
        }
    }
}

/// Whether a bone of this name swings, in small or capital letters.
pub(crate) fn is(bone: &str) -> bool {
    let start = bone.get(..START.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(START))
}

/// How the cloth at the bone `end` lies on the body's bone `on`.
fn lies(rest: &Pose, on: usize, end: usize) -> Option<Lies> {
    let place = rest.position(end);
    let away = (place - rest.position(on)) * Vec3::new(1.0, 0.0, 1.0);
    let body = rest.world[on].inverse();
    // Right under or over the bone there is no way out.
    let out = away.try_normalize().filter(|_| away.length() > 0.01)?;
    Some(Lies {
        on,
        at: body.transform_point3(place),
        out: body.transform_vector3(out).normalize_or_zero(),
    })
}

/// The first bone of each chain of an outfit.
fn starts(model: &Model, outfit: usize) -> Vec<usize> {
    let swings = |at: usize| model.nodes[at].outfit == Some(outfit) && is(&model.nodes[at].name);
    (0..model.nodes.len())
        .filter(|&at| swings(at) && !model.nodes[at].parent.is_some_and(swings))
        .collect()
}

/// Sets how the outfit's cloth swings; `told` is by the name of a chain's first bone, and the
/// others get the usual. Returns a sentence for each thing that cannot be done.
pub fn sway(model: &mut Model, outfit: usize, told: &BTreeMap<String, Sway>) -> Vec<String> {
    let starts = starts(model, outfit);
    model.springs.joints.retain(|j| j.outfit != Some(outfit));
    let mut wrong: Vec<String> = told
        .keys()
        .filter(|name| !starts.iter().any(|&at| model.nodes[at].name == **name))
        .map(|name| format!("'{name}' is not the first bone of a chain in this outfit"))
        .collect();
    if starts.is_empty() {
        return wrong;
    }
    let mut children = vec![Vec::new(); model.nodes.len()];
    for (at, node) in model.nodes.iter().enumerate() {
        if let Some(parent) = node.parent
            && node.outfit == Some(outfit)
            && is(&node.name)
        {
            children[parent].push(at);
        }
    }
    let hits = model.springs.groups.len();
    let body = model.springs.body.clone();
    model.springs.groups.push(body);
    let rest = Pose::rest(model);
    let mut joints = Vec::new();
    for start in starts {
        let name = &model.nodes[start].name;
        if children[start].is_empty() {
            wrong.push(format!(
                "'{name}' does not sway: a bone at its end, also named sway_..., is missing"
            ));
        }
        let how = told.get(name).copied().unwrap_or_default();
        let holder = model.nodes[start].parent;
        let mut open = vec![start];
        while let Some(node) = open.pop() {
            open.extend(&children[node]);
            // The last one is only the end of the one before.
            let Some(&end) = children[node].first() else {
                continue;
            };
            let number = |number: f32, most: f32| {
                if number.is_finite() {
                    number.clamp(0.0, most)
                } else {
                    0.0
                }
            };
            let mut joint = Joint {
                node,
                tail: model.nodes[end].rest.translation,
                stiffness: number(how.stiffness, 100.0),
                gravity: Vec3::NEG_Y * number(how.gravity, 100.0),
                drag: number(how.drag, 1.0),
                radius: number(how.radius, 10.0),
                widest: 0.0,
                center: None,
                hits,
                outfit: Some(outfit),
                lies: holder.and_then(|on| lies(&rest, on, end)),
            };
            loosen(&mut joint, model);
            joints.push(joint);
        }
    }
    model.springs.joints.extend(joints);
    let mut place = vec![0; model.nodes.len()];
    for (at, &node) in model.order.iter().enumerate() {
        place[node] = at;
    }
    model.springs.joints.sort_by_key(|joint| place[joint.node]);
    wrong
}

#[cfg(test)]
#[path = "tests_sway.rs"]
mod tests;
