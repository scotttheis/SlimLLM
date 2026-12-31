//! Where every bone is, and what that does to the points.

use glam::{Mat4, Quat, Vec3};

use crate::gesture::Style;
use crate::model::{Model, Part, Transform};
use crate::spring::Swing;

/// Bone positions, and the face, of one moment.
#[derive(Clone, Debug)]
pub struct Pose {
    /// One for each node, relative to its parent.
    pub local: Vec<Transform>,
    /// One for each node, relative to the floor in the middle.
    pub world: Vec<Mat4>,
}

/// The space the character takes, and the heights a camera needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
    pub head: Vec3,
    pub knees: f32,
}

impl Pose {
    /// As the file has it: arms out.
    #[must_use]
    pub fn rest(model: &Model) -> Self {
        let mut pose = Self {
            local: model.nodes.iter().map(|node| node.rest).collect(),
            world: vec![Mat4::IDENTITY; model.nodes.len()],
        };
        pose.update(model);
        pose
    }

    /// Standing at ease.
    #[must_use]
    pub fn relaxed(model: &Model) -> Self {
        Self::standing(model, Style::Male)
    }

    /// The same as a man or as a woman does it.
    #[must_use]
    pub fn standing(model: &Model, style: Style) -> Self {
        let mut pose = Self::rest(model);
        // The arms hang beside the clothes, so those come first.
        Swing::settled(model, &mut pose);
        crate::stance::relax(&mut pose, model, style);
        Swing::settled(model, &mut pose);
        pose
    }

    /// Works out `world` from `local`, and moves the helper bones along.
    pub fn update(&mut self, model: &Model) {
        self.place(model);
        for rule in &model.constraints {
            let parent = model.nodes[rule.node].parent;
            let parent = parent.map_or_else(|| facing(model), |p| self.world[p]);
            let turn = parent.to_scale_rotation_translation().1;
            let places = [self.position(rule.node), self.position(rule.source)];
            let source = self.local[rule.source].rotation;
            self.local[rule.node].rotation = rule.solve(model, source, turn, places);
            self.place(model);
        }
        if model.extras.follow(&mut self.local) {
            self.place(model);
        }
    }

    pub(crate) fn place(&mut self, model: &Model) {
        let top = facing(model);
        for &at in &model.order {
            let parent = model.nodes[at].parent.map_or(top, |p| self.world[p]);
            self.world[at] = parent * model.extras.collared(&self.local, at).matrix();
        }
    }

    #[must_use]
    pub fn position(&self, node: usize) -> Vec3 {
        self.world[node].w_axis.truncate()
    }

    /// Turns one bone by `by`, given in the room's directions, whatever the bone's own axes are.
    pub fn turn(&mut self, model: &Model, node: usize, by: Quat) {
        self.lean(node, by);
        self.update(model);
    }

    /// Turns one bone by `by` in its own directions; `world` stays until `update`.
    pub(crate) fn turn_own(&mut self, node: usize, by: Quat) {
        let local = &mut self.local[node].rotation;
        *local = (*local * by).normalize();
    }

    /// Moves one bone by `by` in its parent's directions; `world` stays until `update`.
    pub(crate) fn move_own(&mut self, node: usize, by: Vec3) {
        self.local[node].translation += by;
    }

    /// Which way a bone is turned, in the room.
    pub(crate) fn rotation(&self, node: usize) -> Quat {
        self.world[node].to_scale_rotation_translation().1
    }

    /// A way in the room, as the bones carried by `node` see it.
    pub(crate) fn inward(&self, node: usize, way: Vec3) -> Vec3 {
        self.world[node].inverse().transform_vector3(way)
    }

    /// Like `turn`, for several bones at once: `world` stays as it was until `update`.
    pub(crate) fn lean(&mut self, node: usize, by: Quat) {
        let rotation = |matrix: &Mat4| matrix.to_scale_rotation_translation().1;
        let now = rotation(&self.world[node]);
        let to_local = (now.inverse() * by * now).normalize();
        let local = &mut self.local[node].rotation;
        *local = (*local * to_local).normalize();
    }

    /// Moves one bone by `by`, given in the room's directions; `world` stays until `update`.
    pub(crate) fn shift(&mut self, model: &Model, node: usize, by: Vec3) {
        let parent = model.nodes[node].parent;
        let parent = parent.map_or_else(|| facing(model), |parent| self.world[parent]);
        self.local[node].translation += parent.inverse().transform_vector3(by);
    }

    /// Matrices for one part's joints: one for each joint of its skin, or its node's own.
    pub fn joints<'a>(
        &'a self,
        model: &'a Model,
        part: &Part,
    ) -> impl Iterator<Item = Mat4> + use<'a> {
        let skin = part.skin.and_then(|skin| model.skins.get(skin));
        let own = skin.is_none().then(|| self.world[part.node]);
        // A skinned mesh goes where its bones are; its own node's place does not count.
        skin.into_iter()
            .flat_map(|skin| skin.joints.iter().zip(&skin.inverse_bind))
            .map(|(joint, bind)| self.world[*joint] * *bind)
            .chain(own)
    }

    /// Of the character itself: outfits do not count, so the camera stays where it is.
    #[must_use]
    pub fn bounds(&self, model: &Model) -> Bounds {
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        let own = |part: &&Part| !part.prop && part.outfit.is_none();
        for part in model.parts.iter().filter(own) {
            let joints: Vec<Mat4> = self.joints(model, part).collect();
            for (i, point) in part.positions.iter().enumerate() {
                let mut at = Vec3::ZERO;
                for (joint, weight) in part.joints[i].iter().zip(part.weights[i]) {
                    if weight > 0.0 {
                        at += weight * joints[usize::from(*joint)].transform_point3(*point);
                    }
                }
                min = min.min(at);
                max = max.max(at);
            }
        }
        let bone = |name: &str| model.bones.get(name).map(|&node| self.position(node));
        let head = bone("head").unwrap_or(max);
        let knees = bone("leftLowerLeg").map_or(min.y, |knee| knee.y);
        Bounds {
            min,
            max,
            head,
            knees,
        }
    }
}

/// Turns a character that was made facing away.
pub(crate) fn facing(model: &Model) -> Mat4 {
    if model.faces_away {
        Mat4::from_rotation_y(std::f32::consts::PI)
    } else {
        Mat4::IDENTITY
    }
}

/// How strong each face shape of each part is, for faces given by name and strength.
#[must_use]
pub fn face_weights(model: &Model, faces: &[(String, f32)]) -> Vec<Vec<f32>> {
    let mut out: Vec<Vec<f32>> = model
        .parts
        .iter()
        .map(|part| vec![0.0; part.morphs.len()])
        .collect();
    for (name, strength) in faces {
        let Some(face) = model.face(name) else {
            continue;
        };
        let strength = face.shown(*strength);
        for &(node, shape, weight) in &face.morphs {
            for (part, weights) in model.parts.iter().zip(&mut out) {
                if part.node == node
                    && let Some(slot) = weights.get_mut(shape)
                {
                    *slot += strength * weight;
                }
            }
        }
    }
    out
}

impl Part {
    /// The points and normals with the face shapes mixed in, as `x y z nx ny nz`.
    pub fn mix(&self, weights: &[f32], out: &mut Vec<f32>) {
        out.clear();
        for (point, normal) in self.positions.iter().zip(&self.normals) {
            out.extend(point.to_array());
            out.extend(normal.to_array());
        }
        for (morph, &weight) in self.morphs.iter().zip(weights) {
            if weight == 0.0 {
                continue;
            }
            for (point, by, turn) in &morph.moves {
                let at = *point as usize * 6;
                for i in 0..3 {
                    out[at + i] += by[i] * weight;
                    out[at + 3 + i] += turn[i] * weight;
                }
            }
        }
    }
}
