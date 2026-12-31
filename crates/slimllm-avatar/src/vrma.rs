//! Reads VRM animation files (`.vrma`): a motion recorded for any VRM character.

use std::collections::BTreeMap;

use glam::{Quat, Vec3};
use serde_json::Value;

use crate::access::Reader;
use crate::json::{self, Root};
use crate::model::{Model, Node, Transform};
use crate::order::{Clip, Key, bone};
use crate::pose::Pose;
use crate::{Error, Result, build, glb};

/// Moments kept for each second.
const PACE: f32 = 30.0;
/// Longer recordings are refused, in seconds.
const LONGEST: f32 = 300.0;

/// One value over time.
struct Curve<const N: usize> {
    times: Vec<[f32; 1]>,
    values: Vec<[f32; N]>,
    how: How,
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Straight,
    Jumps,
    /// Three values for each time; the middle one is the place, and we go straight between.
    Cubic,
}

impl<const N: usize> Curve<N> {
    /// The two values around `time`, and how far it is between them.
    fn around(&self, time: f32) -> Option<([f32; N], [f32; N], f32)> {
        let next = self.times.partition_point(|at| at[0] <= time);
        let value = |at: usize| {
            let at = if self.how == How::Cubic {
                at * 3 + 1
            } else {
                at
            };
            self.values.get(at).copied()
        };
        let last = self.times.len().checked_sub(1)?;
        let (from, to) = (next.saturating_sub(1), next.min(last));
        let [start, end] = [from, to].map(|at| self.times[at][0]);
        let part = if self.how == How::Jumps || end <= start {
            0.0
        } else {
            ((time - start) / (end - start)).clamp(0.0, 1.0)
        };
        Some((value(from)?, value(to)?, part))
    }
}

fn index(value: &Value) -> Option<usize> {
    usize::try_from(value["node"].as_u64()?).ok()
}

fn names(value: &Value) -> impl Iterator<Item = (String, usize)> {
    let all = value.as_object().into_iter().flatten();
    all.filter_map(|(name, at)| Some((name.clone(), index(at)?)))
}

/// What the file moves.
struct Recorded<'a> {
    reader: Reader<'a>,
    animation: &'a json::Animation,
}

impl Recorded<'_> {
    fn curve<const N: usize>(&self, node: usize, path: &str) -> Result<Option<Curve<N>>> {
        let mut channels = self.animation.channels.iter();
        let channel = channels.find(|c| c.target.node == Some(node) && c.target.path == path);
        let sampler = channel.and_then(|c| self.animation.samplers.get(c.sampler));
        let Some(sampler) = sampler else {
            return Ok(None);
        };
        Ok(Some(Curve {
            times: self.reader.floats(sampler.input)?,
            values: self.reader.floats(sampler.output)?,
            how: match sampler.interpolation.as_deref() {
                Some("STEP") => How::Jumps,
                Some("CUBICSPLINE") => How::Cubic,
                _ => How::Straight,
            },
        }))
    }
}

/// The motion in `bytes` for this character.
pub fn read(bytes: &[u8], model: &Model) -> Result<Clip> {
    let (text, bin) = glb::split(bytes)?;
    let root: Root = json::parse(text)?;
    let about = &root.extensions["VRMC_vrm_animation"];
    if about.is_null() {
        return Err(Error::new("This is not a VRM animation (.vrma) file."));
    }
    let animation = root.animations.first();
    let animation = animation.ok_or_else(|| Error::new("The file holds no motion."))?;
    let (nodes, order) = build::nodes(&root)?;
    let rest = still(nodes, order);
    let recorded = Recorded {
        reader: Reader::new(&root, bin),
        animation,
    };
    let bones: BTreeMap<String, usize> = names(&about["humanoid"]["humanBones"]).collect();
    let faces = ["preset", "custom"].map(|group| names(&about["expressions"][group]));
    let mut turns = Vec::new();
    for (name, node) in &bones {
        // A bone this character does not have is left out.
        if bone(model, name).is_none() || rest.1.local.get(*node).is_none() {
            continue;
        }
        if let Some(curve) = recorded.curve::<4>(*node, "rotation")? {
            turns.push((name.clone(), *node, curve));
        }
    }
    let mut strengths = Vec::new();
    for (name, node) in faces.into_iter().flatten() {
        if model.face(&name).is_some()
            && let Some(curve) = recorded.curve::<3>(node, "translation")?
        {
            strengths.push((name, curve));
        }
    }
    let mut hips = None;
    if let Some(&node) = bones
        .get("hips")
        .filter(|n| rest.1.local.get(**n).is_some())
        && let Some(curve) = recorded.curve::<3>(node, "translation")?
    {
        hips = Some((node, curve));
    }
    let ends = turns.iter().filter_map(|(_, _, c)| c.times.last());
    let ends = ends.chain(strengths.iter().filter_map(|(_, c)| c.times.last()));
    let ends = ends.chain(hips.iter().filter_map(|(_, c)| c.times.last()));
    let long = ends.map(|end| end[0]).fold(0.0, f32::max);
    if turns.is_empty() && strengths.is_empty() && hips.is_none() {
        return Err(Error::new("The file moves nothing this character has."));
    }
    if long > LONGEST {
        return Err(Error::new("The motion is longer than 5 minutes."));
    }
    let own = Pose::rest(model);
    let height = |pose: &Pose, node: Option<&usize>| node.map_or(1.0, |n| pose.position(*n).y);
    let size = height(&own, model.bones.get("hips")) / height(&rest.1, bones.get("hips")).max(0.01);
    let keys = (0..=(long * PACE).ceil() as usize).map(|at| {
        let time = (at as f32 / PACE).min(long);
        Key {
            seconds: if at == 0 { 0.4 } else { 1.0 / PACE },
            bones: turns
                .iter()
                .filter_map(|(name, node, curve)| {
                    let (from, to, part) = curve.around(time)?;
                    let [from, to] = [from, to].map(|q| good(Quat::from_array(q)));
                    Some((name.clone(), rest.level(*node, from.slerp(to, part))))
                })
                .collect(),
            faces: strengths
                .iter()
                .filter_map(|(name, curve)| {
                    let (from, to, part) = curve.around(time)?;
                    let now = from[0] + (to[0] - from[0]) * part;
                    Some((name.clone(), now.clamp(0.0, 1.0)))
                })
                .collect(),
            place: hips.as_ref().and_then(|(node, curve)| {
                let (from, to, part) = curve.around(time)?;
                let now = Vec3::from_array(from).lerp(Vec3::from_array(to), part);
                Some(rest.moved(*node, now) * size)
            }),
            ..Key::default()
        }
    });
    Ok(Clip {
        keys: keys.collect(),
        ..Clip::default()
    })
}

fn good(turn: Quat) -> Quat {
    if turn.length_squared() > f32::EPSILON {
        turn.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// The figure of the recording, in its resting pose.
struct Still(Model, Pose);

fn still(nodes: Vec<Node>, order: Vec<usize>) -> Still {
    let model = Model {
        nodes,
        order,
        ..Model::default()
    };
    let pose = Pose::rest(&model);
    Still(model, pose)
}

impl Still {
    fn above(&self, node: usize) -> glam::Mat4 {
        let parent = self.0.nodes[node].parent;
        parent.map_or(glam::Mat4::IDENTITY, |parent| self.1.world[parent])
    }

    /// A bone's own turn as one along the room's axes, away from the resting pose.
    fn level(&self, node: usize, turn: Quat) -> Quat {
        let above = self.above(node).to_scale_rotation_translation().1;
        let rest: Transform = self.0.nodes[node].rest;
        (above * turn * rest.rotation.inverse() * above.inverse()).normalize()
    }

    fn moved(&self, node: usize, to: Vec3) -> Vec3 {
        let by = to - self.0.nodes[node].rest.translation;
        self.above(node).transform_vector3(by)
    }
}
