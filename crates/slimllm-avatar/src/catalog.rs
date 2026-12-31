//! Everything in a character file that can be moved or changed, by name.

use serde_json::{Value, json};

use crate::look::{Look, color_text, material_name, part_name};
use crate::model::Model;

/// The lists [`catalog`] can give.
pub const LISTS: [&str; 5] = ["summary", "bones", "faces", "parts", "materials"];

/// One of [`LISTS`]; `None` for another name.
#[must_use]
pub fn catalog(model: &Model, look: &Look, what: &str) -> Option<Value> {
    Some(match what {
        "summary" => summary(model),
        "bones" => json!({ "bones": bones(model) }),
        "faces" => json!({ "faces": faces(model) }),
        "parts" => json!({ "parts": parts(model, look) }),
        "materials" => json!({ "materials": materials(model, look) }),
        _ => return None,
    })
}

fn summary(model: &Model) -> Value {
    let standard = model.expressions.iter().filter(|face| face.standard);
    let own = model.expressions.iter().filter(|face| !face.standard);
    let names = 0..model.materials.len();
    json!({
        "bones": model.bones.keys().collect::<Vec<_>>(),
        "other_bones": model.nodes.len().saturating_sub(model.bones.len()),
        "faces": standard.map(|face| &face.name).collect::<Vec<_>>(),
        "more_faces": own.map(|face| &face.name).collect::<Vec<_>>(),
        "mesh_shapes": model.shapes.len(),
        "parts": bodily(model).map(|at| part_name(model, at)).collect::<Vec<_>>(),
        "materials": names.map(|at| material_name(model, at)).collect::<Vec<_>>(),
    })
}

/// Every bone, the ones all characters have first, with the bone each hangs on.
fn bones(model: &Model) -> Vec<Value> {
    let name = |node: usize| {
        let mut known = model.bones.iter();
        let known = known.find(|(_, at)| **at == node);
        known.map_or_else(|| model.nodes[node].name.clone(), |(name, _)| name.clone())
    };
    let known = model.bones.values().copied();
    let own = (0..model.nodes.len()).filter(|node| !model.bones.values().any(|at| at == node));
    let on = |node: usize| model.nodes[node].parent.map(name);
    let all = known.chain(own).filter(|node| !name(*node).is_empty());
    all.map(|node| json!({ "name": name(node), "on": on(node) }))
        .collect()
}

fn faces(model: &Model) -> Vec<&str> {
    let all = model.expressions.iter();
    let own = model.shapes.iter();
    let own = own.filter(|shape| model.expression(&shape.name).is_none());
    all.chain(own).map(|face| face.name.as_str()).collect()
}

fn parts(model: &Model, look: &Look) -> Vec<Value> {
    let part = |at: usize| {
        let material = model.parts[at].material.map(|m| material_name(model, m));
        json!({
            "name": part_name(model, at),
            "material": material,
            "shown": !look.is_hidden(at),
        })
    };
    bodily(model).map(part).collect()
}

/// The parts of the character itself.
fn bodily(model: &Model) -> impl Iterator<Item = usize> {
    (0..model.parts.len()).filter(|at| !model.parts[*at].prop)
}

fn materials(model: &Model, look: &Look) -> Vec<Value> {
    let material = |at: usize| {
        let mut changed = look.changed();
        let changed = changed.find(|(m, _)| *m == at).map(|(_, now)| now);
        let now = changed.unwrap_or(&model.materials[at]);
        let toon = now.toon();
        json!({
            "name": material_name(model, at),
            "color": color_text(&now.color),
            "opacity": now.color[3],
            "has_picture": now.color_texture.is_some(),
            "glow": color_text(&now.glow),
            "shade": toon.map(|toon| color_text(&toon.shade)),
            "rim": toon.map(|toon| color_text(&toon.rim)),
            "outline": toon.and_then(|t| t.outline.as_ref()).map(|o| color_text(&o.color)),
            "changed": changed.is_some(),
        })
    };
    (0..model.materials.len()).map(material).collect()
}
