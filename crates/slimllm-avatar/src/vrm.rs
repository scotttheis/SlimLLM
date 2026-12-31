//! What VRM adds to a glTF file: bone names, faces and who made it. Version 0.x is read into
//! version 1.0's names.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::json::Root;
use crate::lookat;
use crate::model::{Expression, Info, Model, Override};
use crate::{Error, Result, paint};

/// The standard faces of VRM 1.0.
const FACES: [&str; 18] = [
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
    "blink",
    "blinkLeft",
    "blinkRight",
    "lookUp",
    "lookDown",
    "lookLeft",
    "lookRight",
    "neutral",
];

fn index(value: &Value) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// Fills in `model`, whose nodes and parts are already there.
pub fn read(root: &Root, model: &mut Model) -> Result<()> {
    let (new, old) = (&root.extensions["VRMC_vrm"], &root.extensions["VRM"]);
    if new.is_object() {
        model.info = info(&new["meta"], "1.0");
        let bones = new["humanoid"]["humanBones"].as_object();
        model.bones = bones
            .into_iter()
            .flatten()
            .filter_map(|(name, bone)| Some((name.clone(), index(&bone["node"])?)))
            .collect();
        model.expressions = expressions(&new["expressions"]);
    } else if old.is_object() {
        model.faces_away = true;
        model.info = info(&old["meta"], "0.x");
        model.bones = old_bones(&old["humanoid"]["humanBones"]);
        model.expressions = old_expressions(root, &old["blendShapeMaster"]["blendShapeGroups"]);
    } else {
        return Err(Error::new(
            "This is a 3D model, but not a VRM character: it has no named bones.",
        ));
    }
    model.look_at = lookat::read(root);
    let nodes = model.nodes.len();
    model.bones.retain(|_, node| *node < nodes);
    if !model.bones.contains_key("hips") || !model.bones.contains_key("head") {
        return Err(Error::new("The character has no hips or head bone."));
    }
    for face in &mut model.expressions {
        face.morphs.retain(|(node, ..)| *node < nodes);
    }
    Ok(())
}

fn info(meta: &Value, vrm: &'static str) -> Info {
    let first = |names: [&str; 2]| {
        let found = names.iter().map(|name| text(&meta[*name]));
        found
            .into_iter()
            .find(|t| !t.is_empty())
            .unwrap_or_default()
    };
    let mut authors: Vec<String> = list(&meta["authors"]).iter().map(text).collect();
    authors.push(text(&meta["author"]));
    authors.retain(|name| !name.is_empty());
    Info {
        title: first(["name", "title"]),
        authors,
        licence: first(["licenseUrl", "licenseName"]),
        vrm,
    }
}

fn old_bones(bones: &Value) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for bone in list(bones) {
        let name = text(&bone["bone"]);
        // Version 1.0 renamed the thumb's bones: its first one is the metacarpal.
        let name = match name.strip_suffix("ThumbProximal") {
            Some(side) => format!("{side}ThumbMetacarpal"),
            None => name.replace("ThumbIntermediate", "ThumbProximal"),
        };
        if let Some(node) = index(&bone["node"])
            && !name.is_empty()
        {
            found.insert(name, node);
        }
    }
    found
}

fn override_of(value: &Value) -> Override {
    match value.as_str() {
        Some("none") => Override::None,
        Some("block") => Override::Block,
        Some("blend") => Override::Blend(1.0),
        _ => Override::Unsaid,
    }
}

fn expressions(from: &Value) -> Vec<Expression> {
    let group = |key: &str, standard: bool| {
        let faces = from[key].as_object().into_iter().flatten();
        faces
            .map(|(name, face)| Expression {
                name: name.clone(),
                standard,
                binary: face["isBinary"].as_bool().unwrap_or(false),
                morphs: list(&face["morphTargetBinds"])
                    .iter()
                    .filter_map(|bind| {
                        let weight = bind["weight"].as_f64().unwrap_or(1.0) as f32;
                        Some((index(&bind["node"])?, index(&bind["index"])?, weight))
                    })
                    .collect(),
                paints: paint::read(face),
                blink: override_of(&face["overrideBlink"]),
                mouth: override_of(&face["overrideMouth"]),
                look: override_of(&face["overrideLookAt"]),
            })
            .collect::<Vec<_>>()
    };
    let mut faces = group("preset", true);
    faces.extend(group("custom", false));
    faces
}

/// The 1.0 name of a 0.x face.
fn new_name(old: &str) -> Option<&'static str> {
    let name = match old.to_ascii_lowercase().as_str() {
        "a" => "aa",
        "i" => "ih",
        "u" => "ou",
        "e" => "ee",
        "o" => "oh",
        "joy" => "happy",
        "fun" => "relaxed",
        "sorrow" => "sad",
        "blink_l" => "blinkLeft",
        "blink_r" => "blinkRight",
        other => return FACES.into_iter().find(|f| f.eq_ignore_ascii_case(other)),
    };
    Some(name)
}

fn old_expressions(root: &Root, groups: &Value) -> Vec<Expression> {
    let mut faces: Vec<Expression> = Vec::new();
    for group in list(groups) {
        // `unknown` is what 0.x calls the file's own faces; some are standard ones in 1.0.
        let own = text(&group["name"]);
        let standard = match text(&group["presetName"]).as_str() {
            "" | "unknown" => new_name(&own).filter(|name| name.len() > 2),
            preset => new_name(preset),
        };
        let name = standard.map_or(own, str::to_owned);
        if name.is_empty() || faces.iter().any(|f| f.name == name) {
            continue;
        }
        let mut morphs = Vec::new();
        for bind in list(&group["binds"]) {
            let (Some(mesh), Some(shape)) = (index(&bind["mesh"]), index(&bind["index"])) else {
                continue;
            };
            // Strengths go to 100 here, and binds name a mesh instead of a node.
            let weight = bind["weight"].as_f64().unwrap_or(100.0) as f32 / 100.0;
            let users = root.nodes.iter().enumerate();
            let users = users.filter(|(_, node)| node.mesh == Some(mesh));
            morphs.extend(users.map(|(node, _)| (node, shape, weight)));
        }
        faces.push(Expression {
            name,
            standard: standard.is_some(),
            binary: group["isBinary"].as_bool().unwrap_or(false),
            morphs,
            paints: paint::read_old(root, group),
            ..Expression::default()
        });
    }
    faces
}
