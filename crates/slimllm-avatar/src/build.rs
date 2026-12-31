//! Turns the file's lists into a [`Model`].

use std::collections::HashMap;
use std::rc::Rc;

use glam::{Mat4, Quat, Vec3};

use crate::access::Reader;
use crate::json::{self, Root};
use crate::model::{Expression, Model, Morph, Node, Part, Skin, Transform};
use crate::{Error, Result, constraint, materials, spring_read, vrm};

fn damaged(what: &str) -> Error {
    Error::new(format!("The file is damaged: {what}."))
}

pub fn model(root: &Root, bin: &[u8]) -> Result<Model> {
    let reader = Reader::new(root, bin);
    let (nodes, order) = nodes(root)?;
    let mut model = Model {
        constraints: constraint::read(root, &nodes),
        nodes,
        order,
        ..Model::default()
    };
    // Before the slow work, so a file that is no character fails at once.
    vrm::read(root, &mut model)?;
    spring_read::read(root, &mut model);
    model.skins = skins(root, &reader)?;
    (model.materials, model.textures) = materials::read(root, &reader)?;
    model.parts = parts(root, &reader, &model.skins, model.materials.len())?;
    if model.parts.is_empty() {
        return Err(Error::new("The character has nothing to draw."));
    }
    crate::faces::guess(&mut model);
    model.shapes = shapes(root, &model);
    crate::bite::add(&mut model);
    model.extras = crate::extras::Extras::find(&model);
    model.supple = crate::supple::reach(root);
    crate::supple::add(&mut model, 0);
    Ok(model)
}

/// Every piece of every mesh, on the node that has it.
pub(crate) fn parts(
    root: &Root,
    reader: &Reader<'_>,
    skins: &[Skin],
    materials: usize,
) -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    let mut lists = Lists::new(reader);
    for (at, node) in root.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh else { continue };
        let mesh = root.meshes.get(mesh);
        for primitive in &mesh.ok_or_else(|| damaged("a missing mesh"))?.primitives {
            // Points and lines are not drawn.
            if primitive.mode.unwrap_or(4) != 4 {
                continue;
            }
            let joints = match node.skin {
                Some(skin) => {
                    let skin = skins.get(skin);
                    skin.ok_or_else(|| damaged("a missing skin"))?.joints.len()
                }
                None => 0,
            };
            let mut part = lists.part(primitive, joints)?;
            part.node = at;
            part.skin = node.skin;
            part.material = primitive.material.filter(|m| *m < materials);
            if !part.indices.is_empty() {
                parts.push(part);
            }
        }
    }
    Ok(parts)
}

/// Every face shape of the meshes by its own name; the same name on two meshes is one shape.
fn shapes(root: &Root, model: &Model) -> Vec<Expression> {
    let mut shapes: Vec<Expression> = Vec::new();
    for (at, node) in root.nodes.iter().enumerate() {
        let count = model.parts.iter().filter(|part| part.node == at);
        let count = count.map(|part| part.morphs.len()).max().unwrap_or(0);
        let Some(mesh) = node.mesh.and_then(|mesh| root.meshes.get(mesh)) else {
            continue;
        };
        let inner = mesh.primitives.first().map(|first| &first.extras);
        let named = [Some(&mesh.extras), inner];
        let mut named = named.into_iter().flatten().map(|e| &e["targetNames"]);
        let names = named.find(|names| names.is_array());
        for shape in 0..count {
            let name = names.and_then(|names| names[shape].as_str());
            let name = name.filter(|name| !name.is_empty());
            let name = name.map_or_else(|| format!("{} shape {shape}", node.name), str::to_owned);
            let bind = (at, shape, 1.0);
            match shapes.iter_mut().find(|known| known.name == name) {
                Some(known) => known.morphs.push(bind),
                None => shapes.push(Expression {
                    name,
                    morphs: vec![bind],
                    ..Expression::default()
                }),
            }
        }
    }
    shapes
}

fn transform(node: &json::Node) -> Transform {
    let mut rest = Transform::default();
    if let Some(matrix) = node.matrix {
        let matrix = Mat4::from_cols_array(&matrix);
        if matrix.determinant().abs() > f32::EPSILON {
            (rest.scale, rest.rotation, rest.translation) = matrix.to_scale_rotation_translation();
        }
        return rest;
    }
    if let Some(at) = node.translation {
        rest.translation = Vec3::from_array(at);
    }
    if let Some(turn) = node.rotation {
        let turn = Quat::from_array(turn);
        if turn.length_squared() > f32::EPSILON {
            rest.rotation = turn.normalize();
        }
    }
    if let Some(scale) = node.scale {
        rest.scale = Vec3::from_array(scale);
    }
    rest
}

pub(crate) fn nodes(root: &Root) -> Result<(Vec<Node>, Vec<usize>)> {
    let mut nodes: Vec<Node> = root
        .nodes
        .iter()
        .map(|from| Node {
            name: from.name.clone(),
            parent: None,
            rest: transform(from),
            outfit: None,
        })
        .collect();
    for (parent, from) in root.nodes.iter().enumerate() {
        for &child in &from.children {
            let child = nodes
                .get_mut(child)
                .ok_or_else(|| damaged("a missing bone"))?;
            if child.parent.replace(parent).is_some() {
                return Err(damaged("a bone with two parents"));
            }
        }
    }
    let mut order: Vec<usize> = (0..nodes.len())
        .filter(|&i| nodes[i].parent.is_none())
        .collect();
    let mut next = 0;
    while let Some(&at) = order.get(next) {
        order.extend(&root.nodes[at].children);
        next += 1;
    }
    // Bones in a loop have no top one, so they were never reached.
    if order.len() != nodes.len() {
        return Err(damaged("bones that go in a circle"));
    }
    Ok((nodes, order))
}

pub(crate) fn skins(root: &Root, reader: &Reader<'_>) -> Result<Vec<Skin>> {
    let one = |from: &json::Skin| {
        if from.joints.is_empty() || from.joints.iter().any(|j| *j >= root.nodes.len()) {
            return Err(damaged("a skin without its bones"));
        }
        let mut inverse_bind = match from.inverse_bind_matrices {
            Some(at) => reader
                .floats::<16>(at)?
                .iter()
                .map(Mat4::from_cols_array)
                .collect(),
            None => Vec::new(),
        };
        inverse_bind.resize(from.joints.len(), Mat4::IDENTITY);
        Ok(Skin {
            joints: from.joints.clone(),
            inverse_bind,
        })
    };
    root.skins.iter().map(one).collect()
}

type Moves = Rc<Vec<(u32, Vec3)>>;

/// Parts of one mesh often share their point lists, so each list is read once.
struct Lists<'a> {
    reader: &'a Reader<'a>,
    vectors: HashMap<usize, Rc<Vec<[f32; 3]>>>,
    moves: HashMap<usize, Moves>,
}

impl<'a> Lists<'a> {
    fn new(reader: &'a Reader<'a>) -> Self {
        Self {
            reader,
            vectors: HashMap::new(),
            moves: HashMap::new(),
        }
    }

    fn vectors(&mut self, at: usize) -> Result<Rc<Vec<[f32; 3]>>> {
        if let Some(list) = self.vectors.get(&at) {
            return Ok(Rc::clone(list));
        }
        let list = Rc::new(self.reader.floats::<3>(at)?);
        self.vectors.insert(at, Rc::clone(&list));
        Ok(list)
    }

    /// A face shape's list without the points it leaves alone.
    fn moves(&mut self, at: Option<usize>) -> Result<Moves> {
        let Some(at) = at else {
            return Ok(Rc::default());
        };
        if let Some(list) = self.moves.get(&at) {
            return Ok(Rc::clone(list));
        }
        let all = self.reader.floats::<3>(at)?;
        let list = all.iter().enumerate().filter_map(|(i, by)| {
            let by = Vec3::from_array(*by);
            (by != Vec3::ZERO).then_some((i as u32, by))
        });
        let list = Rc::new(list.collect::<Vec<_>>());
        self.moves.insert(at, Rc::clone(&list));
        Ok(list)
    }

    fn part(&mut self, from: &json::Primitive, joint_count: usize) -> Result<Part> {
        let attributes = &from.attributes;
        let positions = attributes.position.ok_or_else(|| damaged("no points"))?;
        let positions = self.vectors(positions)?;
        let corners = match from.indices {
            Some(at) => self.reader.indices(at)?,
            None => (0..positions.len() as u32).collect(),
        };
        // Keep only the points this part uses.
        let mut place = vec![u32::MAX; positions.len()];
        let mut used: Vec<usize> = Vec::new();
        let mut indices = Vec::with_capacity(corners.len());
        for corner in corners.as_chunks::<3>().0.iter().flatten() {
            let slot = place.get_mut(*corner as usize);
            let slot = slot.ok_or_else(|| damaged("a triangle without its points"))?;
            if *slot == u32::MAX {
                *slot = used.len() as u32;
                used.push(*corner as usize);
            }
            indices.push(*slot);
        }
        let points: Vec<Vec3> = used.iter().map(|&i| positions[i].into()).collect();
        let normals = match attributes.normal {
            Some(at) => {
                let all = self.vectors(at)?;
                let pick = |&i: &usize| all.get(i).map_or(Vec3::Y, |n| Vec3::from_array(*n));
                used.iter().map(pick).collect()
            }
            None => smooth_normals(&points, &indices),
        };
        let uvs = match attributes.texcoord_0 {
            Some(at) => self.reader.floats::<2>(at)?,
            None => Vec::new(),
        };
        let (mut joints, mut weights) = (Vec::new(), Vec::new());
        if joint_count > 0
            && let (Some(j), Some(w)) = (attributes.joints_0, attributes.weights_0)
        {
            joints = self.reader.floats::<4>(j)?;
            weights = self.reader.floats::<4>(w)?;
        }
        let hold = |&i: &usize| {
            let joint = joints.get(i).copied().unwrap_or_default();
            let weight = weights.get(i).copied().unwrap_or_default();
            held(joint, weight, joint_count)
        };
        let (joints, weights) = used.iter().map(hold).unzip();
        let mut morphs = Vec::with_capacity(from.targets.len());
        for target in &from.targets {
            let moves = self.moves(target.position)?;
            let turns = self.moves(target.normal)?;
            morphs.push(morph(&moves, &turns, &place));
        }
        Ok(Part {
            uvs: used
                .iter()
                .map(|&i| uvs.get(i).copied().unwrap_or_default())
                .collect(),
            positions: points,
            normals,
            joints,
            weights,
            indices,
            morphs,
            ..Part::default()
        })
    }
}

/// Joints in range, and weights that add up to one.
fn held(joint: [f32; 4], weight: [f32; 4], count: usize) -> ([u16; 4], [f32; 4]) {
    let mut joints = [0; 4];
    let mut weights = [0.0; 4];
    for i in 0..4 {
        if weight[i] > 0.0 && (joint[i] as usize) < count {
            joints[i] = joint[i] as u16;
            weights[i] = weight[i];
        }
    }
    let sum: f32 = weights.iter().sum();
    if sum > f32::EPSILON {
        (joints, weights.map(|w| w / sum))
    } else {
        ([0; 4], [1.0, 0.0, 0.0, 0.0])
    }
}

fn morph(moves: &[(u32, Vec3)], turns: &[(u32, Vec3)], place: &[u32]) -> Morph {
    let here = |i: u32| place.get(i as usize).copied().filter(|p| *p != u32::MAX);
    let mut out: Vec<(u32, Vec3, Vec3)> = Vec::new();
    // Both lists are in the same rising order.
    let mut turns = turns.iter().peekable();
    let mut moves = moves.iter().peekable();
    loop {
        let next = match (moves.peek(), turns.peek()) {
            (Some(m), Some(t)) => m.0.min(t.0),
            (Some(m), None) => m.0,
            (None, Some(t)) => t.0,
            (None, None) => break,
        };
        let by = moves.next_if(|m| m.0 == next).map_or(Vec3::ZERO, |m| m.1);
        let turn = turns.next_if(|t| t.0 == next).map_or(Vec3::ZERO, |t| t.1);
        if let Some(point) = here(next) {
            out.push((point, by, turn));
        }
    }
    Morph { moves: out }
}

fn smooth_normals(points: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; points.len()];
    for corner in indices.as_chunks::<3>().0 {
        let [a, b, c] = corner.map(|i| i as usize);
        let across = (points[b] - points[a]).cross(points[c] - points[a]);
        for i in [a, b, c] {
            normals[i] += across;
        }
    }
    normals
        .into_iter()
        .map(|n| n.try_normalize().unwrap_or(Vec3::Y))
        .collect()
}
