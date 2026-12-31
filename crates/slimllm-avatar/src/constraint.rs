//! Helper bones that follow other bones, so sleeves and twisted wrists look right: roll, aim
//! and rotation, as in `VRMC_node_constraint` 1.0.

use glam::{Quat, Vec3};
use serde_json::Value;

use crate::json::Root;
use crate::model::{Model, Node};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follow {
    /// Copies the turn around one of the follower's own axes.
    Roll(Vec3),
    /// Points one of the follower's own axes at the other bone.
    Aim(Vec3),
    /// Copies the whole turn.
    Rotation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraint {
    pub node: usize,
    pub source: usize,
    pub follow: Follow,
    /// 0 to 1.
    pub weight: f32,
}

fn axis(name: &Value) -> Option<Vec3> {
    Some(match name.as_str()? {
        "X" | "PositiveX" => Vec3::X,
        "Y" | "PositiveY" => Vec3::Y,
        "Z" | "PositiveZ" => Vec3::Z,
        "NegativeX" => Vec3::NEG_X,
        "NegativeY" => Vec3::NEG_Y,
        "NegativeZ" => Vec3::NEG_Z,
        _ => return None,
    })
}

fn one(node: usize, from: &Value) -> Option<Constraint> {
    let (rule, follow) = if let Some(rule) = from.get("roll") {
        (rule, Follow::Roll(axis(&rule["rollAxis"])?))
    } else if let Some(rule) = from.get("aim") {
        (rule, Follow::Aim(axis(&rule["aimAxis"])?))
    } else {
        (from.get("rotation")?, Follow::Rotation)
    };
    Some(Constraint {
        node,
        source: usize::try_from(rule["source"].as_u64()?).ok()?,
        follow,
        weight: rule["weight"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32,
    })
}

/// The file's rules, each after the ones it builds on. A rule that makes no sense is left out.
pub fn read(root: &Root, nodes: &[Node]) -> Vec<Constraint> {
    let all: Vec<Constraint> = root
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| one(i, &n.extensions["VRMC_node_constraint"]["constraint"]))
        .filter(|c| c.source < nodes.len() && c.source != c.node)
        .collect();
    let mut ordered = Vec::with_capacity(all.len());
    let mut seen = vec![false; all.len()];
    for at in 0..all.len() {
        visit(at, &all, nodes, &mut seen, &mut ordered);
    }
    ordered
}

fn visit(
    at: usize,
    all: &[Constraint],
    nodes: &[Node],
    seen: &mut [bool],
    ordered: &mut Vec<Constraint>,
) {
    if std::mem::replace(&mut seen[at], true) {
        return;
    }
    let above = |node: usize| std::iter::successors(Some(node), |&n| nodes[n].parent);
    let needs = |other: usize| {
        let moved = all[other].node;
        above(all[at].source).any(|n| n == moved) || above(all[at].node).skip(1).any(|n| n == moved)
    };
    for other in (0..all.len()).filter(|&other| other != at && needs(other)) {
        visit(other, all, nodes, seen, ordered);
    }
    ordered.push(all[at]);
}

impl Constraint {
    /// The follower's new turn, relative to its parent. `local` is the source's turn now;
    /// `parent`, `here` and `there` are the follower's parent's turn and both bones' places
    /// in the room.
    pub fn solve(
        &self,
        model: &Model,
        local: Quat,
        parent: Quat,
        [here, there]: [Vec3; 2],
    ) -> Quat {
        let rest = model.nodes[self.node].rest.rotation;
        let source_rest = model.nodes[self.source].rest.rotation;
        let target = match self.follow {
            Follow::Roll(axis) => {
                let turned = source_rest.inverse() * local;
                let in_parent = source_rest * turned * source_rest.inverse();
                let own = rest.inverse() * in_parent * rest;
                let swing = Quat::from_rotation_arc(axis, (own * axis).normalize_or(axis));
                rest * swing.inverse() * own
            }
            Follow::Aim(axis) => {
                let Some(to) = (there - here).try_normalize() else {
                    return rest;
                };
                let from = (parent * rest * axis).normalize_or(to);
                parent.inverse() * Quat::from_rotation_arc(from, to) * parent * rest
            }
            Follow::Rotation => rest * (source_rest.inverse() * local),
        };
        rest.slerp(target.normalize(), self.weight).normalize()
    }
}
