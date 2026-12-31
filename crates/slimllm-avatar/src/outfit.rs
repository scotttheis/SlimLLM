//! Clothes from a file of their own, put on a loaded character. Nothing is fitted: the file has
//! the character's own bones, so its clothes go where the body goes. Wings, a tail and cloth that
//! sways ([`crate::sway`]) bring bones of their own, which hang on the character's.

use std::collections::{BTreeMap, HashMap};

use glam::Mat4;

use crate::access::Reader;
use crate::limbs::Limb;
use crate::model::{Material, Model, Node, Shading, Skin};
use crate::{Error, Result, build, glb, json, materials, sway};

/// Bones further than this from the character's own, in metres, are those of another body.
const NEAR: f32 = 0.02;
/// Bind matrices closer than this are the same.
const SAME: f32 = 1e-4;

/// A wing, a tail or swaying cloth with more bones than this in a row is refused.
const LONGEST: usize = 64;

/// Where every node is, before anything moves.
fn places(nodes: &[Node], order: &[usize]) -> Vec<Mat4> {
    let mut places = vec![Mat4::IDENTITY; nodes.len()];
    for &at in order {
        let parent = nodes[at].parent.map_or(Mat4::IDENTITY, |p| places[p]);
        places[at] = parent * nodes[at].rest.matrix();
    }
    places
}

/// The character's own nodes by name. A bone comes before a mesh of the same name.
fn names(model: &Model) -> HashMap<&str, usize> {
    let mut names = HashMap::new();
    let bones = model.skins.iter().flat_map(|skin| &skin.joints).copied();
    for at in bones.chain(0..model.nodes.len()) {
        // The wings of one outfit are not those of the next.
        if model.nodes[at].outfit.is_none() {
            names.entry(model.nodes[at].name.as_str()).or_insert(at);
        }
    }
    names
}

fn same(one: &Skin, two: &Skin) -> bool {
    let mut binds = one.inverse_bind.iter().zip(&two.inverse_bind);
    one.joints == two.joints && binds.all(|(a, b)| a.abs_diff_eq(*b, SAME))
}

/// The bones of a file as those of the character.
struct Bones<'a> {
    /// The character's own by name, and where all of them are.
    known: HashMap<&'a str, usize>,
    here: Vec<Mat4>,
    /// Those of the file, and where they are.
    nodes: &'a [Node],
    there: Vec<Mat4>,
    outfit: usize,
    /// Wings, tails and swaying cloth, to be added after the character's nodes, and which of the file's they are.
    more: Vec<Node>,
    more_at: HashMap<usize, usize>,
}

impl Bones<'_> {
    /// The character's bone for one of the file that clothes hang on.
    fn take(&mut self, joint: usize, before: usize) -> Result<usize> {
        if before > LONGEST {
            return Err(Error::new("a wing, tail or sway chain with too many bones"));
        }
        if let Some(&own) = self.more_at.get(&joint) {
            return Ok(own);
        }
        let from = &self.nodes[joint];
        // Swaying cloth always has its own, also when the character has one of that name.
        let sways = sway::is(&from.name);
        if !sways && let Some(&own) = self.known.get(from.name.as_str()) {
            self.near(own, joint)?;
            return Ok(own);
        }
        let brings = sways || Limb::of(&from.name).is_some();
        let holder = from.parent.filter(|_| brings);
        let holder = holder.ok_or_else(|| {
            Error::new(format!(
                "made for another character: it has no bone named {}",
                from.name
            ))
        })?;
        // Down to the bone of the body that carries it all; `build::nodes` allows no circles.
        let parent = self.take(holder, before + 1)?;
        let own = self.here.len();
        self.here.push(self.here[parent] * from.rest.matrix());
        self.near(own, joint)?;
        self.more.push(Node {
            name: from.name.clone(),
            parent: Some(parent),
            rest: from.rest,
            outfit: Some(self.outfit),
        });
        self.more_at.insert(joint, own);
        Ok(own)
    }

    fn near(&self, own: usize, joint: usize) -> Result<()> {
        let apart = self.here[own].w_axis.distance(self.there[joint].w_axis);
        // Not a number is not near either.
        if apart.is_nan() || apart > NEAR {
            return Err(Error::new("made for another body"));
        }
        Ok(())
    }
}

/// Puts the clothes of another file on a loaded character, as an outfit called `name`, and
/// returns the outfit's number, from 0. They are seen until [`crate::look::Look::wear`] says
/// what is worn. All or nothing: on an error the model is as before.
pub fn add_outfit(model: &mut Model, name: &str, bytes: &[u8]) -> Result<usize> {
    let (json, bin) = glb::split(bytes)?;
    let root = json::parse(json)?;
    let reader = Reader::new(&root, bin);
    let (nodes, order) = build::nodes(&root)?;
    let skins = build::skins(&root, &reader)?;
    let mut parts = build::parts(&root, &reader, &skins, root.materials.len())?;
    if parts.is_empty() {
        return Err(Error::new("There are no clothes in the file."));
    }

    // Which bones the clothes really hang on.
    let mut used: Vec<Vec<bool>> = skins.iter().map(|s| vec![false; s.joints.len()]).collect();
    for part in &parts {
        let Some(skin) = part.skin else {
            let mesh = &nodes[part.node].name;
            return Err(Error::new(format!("'{mesh}' is not held by any bones.")));
        };
        for (joints, weights) in part.joints.iter().zip(&part.weights) {
            for (joint, weight) in joints.iter().zip(weights) {
                used[skin][usize::from(*joint)] |= *weight > 0.0;
            }
        }
    }

    let outfits = model.parts.iter().filter_map(|part| part.outfit).max();
    let outfit = outfits.map_or(0, |last| last + 1);
    let mut bones = Bones {
        known: names(model),
        here: places(&model.nodes, &model.order),
        nodes: &nodes,
        there: places(&nodes, &order),
        outfit,
        more: Vec::new(),
        more_at: HashMap::new(),
    };
    let mut added: Vec<Skin> = Vec::new();
    // The place in the model of each skin of the file.
    let mut skin_at = vec![None; skins.len()];
    for (at, skin) in skins.into_iter().enumerate() {
        if !used[at].contains(&true) {
            continue;
        }
        let mut joints = Vec::with_capacity(skin.joints.len());
        for (joint, used) in skin.joints.iter().zip(&used[at]) {
            // No point hangs on a bone that is not there, so any will do.
            let any = bones.known.get(nodes[*joint].name.as_str()).copied();
            joints.push(if *used {
                bones.take(*joint, 0)?
            } else {
                any.unwrap_or(0)
            });
        }
        let skin = Skin { joints, ..skin };
        let mut all = model.skins.iter().chain(&added);
        skin_at[at] = Some(all.position(|own| same(own, &skin)).unwrap_or_else(|| {
            added.push(skin);
            model.skins.len() + added.len() - 1
        }));
    }
    // The end of a chain holds no cloth, but tells how long the last bone is.
    for &at in &order {
        let held = nodes[at]
            .parent
            .is_some_and(|on| sway::is(&nodes[on].name) && bones.more_at.contains_key(&on));
        if held && sway::is(&nodes[at].name) {
            bones.take(at, 0)?;
        }
    }
    let more = bones.more;
    let (mut paints, pictures) = materials::read(&root, &reader)?;

    // The same light on the clothes as on the body, or they look pasted on.
    if !model.materials.iter().any(|own| own.toon().is_some()) {
        for paint in paints.iter_mut().filter(|paint| paint.toon().is_some()) {
            paint.shading = Shading::Soft;
        }
    }

    // Nothing can go wrong from here on.
    for bone in more {
        model.order.push(model.nodes.len());
        model.nodes.push(bone);
    }
    let first = model.textures.len();
    for (picture, _) in paints.iter_mut().flat_map(Material::pictures) {
        picture.texture += first;
    }
    let mut node_at = HashMap::new();
    for part in &mut parts {
        part.node = *node_at.entry(part.node).or_insert_with_key(|mesh| {
            let at = model.nodes.len();
            model.nodes.push(Node {
                name: format!("{name} {}", nodes[*mesh].name),
                ..Node::default()
            });
            model.order.push(at);
            at
        });
        part.skin = part.skin.and_then(|skin| skin_at[skin]);
        part.material = part.material.map(|at| at + model.materials.len());
        part.outfit = Some(outfit);
        // Clothes do not follow the face.
        part.morphs.clear();
    }
    model.skins.extend(added);
    model.materials.extend(paints);
    model.textures.extend(pictures);
    let first = model.parts.len();
    model.parts.extend(parts);
    crate::supple::add(model, first);
    sway::sway(model, outfit, &BTreeMap::new());
    Ok(outfit)
}
