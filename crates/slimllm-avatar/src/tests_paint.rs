use serde_json::json;

use super::*;
use crate::model::{Expression, Shading, TextureRef, Toon};

fn near(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

fn face(name: &str, binary: bool, paints: Vec<Paint>) -> Expression {
    Expression {
        name: name.into(),
        binary,
        paints,
        ..Expression::default()
    }
}

/// One anime material whose colour picture and matcap are the same picture.
fn model(faces: Vec<Expression>) -> Model {
    let root = json!({ "materials": [{
        "name": "Eyes",
        "pbrMetallicRoughness": {
            "baseColorFactor": [1.0, 0.5, 0.0, 1.0],
            "baseColorTexture": { "index": 0 },
        },
        "extensions": { "VRMC_materials_mtoon": {
            "shadeColorFactor": [0.2, 0.2, 0.2],
            "outlineWidthMode": "worldCoordinates", "outlineWidthFactor": 0.01,
        } },
    }] });
    let root: Root = serde_json::from_value(root).expect("a root");
    let mut material = crate::materials::plain(&root.materials[0]);
    let picture = TextureRef {
        texture: 0,
        offset: [0.0; 2],
        scale: [1.0; 2],
    };
    material.color_texture = Some(picture);
    let toon: &mut Toon = material.toon_mut().expect("anime");
    toon.matcap_texture = Some(TextureRef {
        texture: 1,
        ..picture
    });
    Model {
        materials: vec![material],
        expressions: faces,
        ..Model::default()
    }
}

fn now(model: &Model, faces: &[(&str, f32)]) -> Vec<(usize, Material)> {
    let faces: Vec<_> = faces.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect();
    painted(model, &Look::default(), &faces)
}

#[test]
fn a_face_shifts_its_picture_but_not_the_matcap() {
    let slide = Paint::Place(0, [0.25, 0.5], [1.0, 1.0]);
    let model = model(vec![face("happy", true, vec![slide])]);
    assert!(now(&model, &[]).is_empty());
    assert!(now(&model, &[("happy", 0.4)]).is_empty(), "on or off");
    let changed = now(&model, &[("happy", 0.7)]);
    let (at, material) = &changed[0];
    assert_eq!((*at, changed.len()), (0, 1));
    assert_eq!(material.color_texture.map(|t| t.offset), Some([0.25, 0.5]));
    let matcap = material.toon().and_then(|toon| toon.matcap_texture);
    assert_eq!(matcap.map(|t| t.offset), Some([0.0, 0.0]));
}

#[test]
fn colours_come_gently_and_add_up() {
    let red = Paint::Tint(0, Tone::Color, [1.0, 0.0, 0.0, 0.5]);
    let shade = Paint::Tint(0, Tone::Shade, [0.4, 0.2, 0.2, 1.0]);
    let line = Paint::Tint(0, Tone::Outline, [1.0; 4]);
    let faces = vec![
        face("angry", false, vec![red, shade, line]),
        face("sad", false, vec![red]),
    ];
    let model = model(faces);
    let half = &now(&model, &[("angry", 0.5)])[0].1;
    assert!(near(&half.color, &[1.0, 0.25, 0.0, 0.75]));
    let Shading::Toon(toon) = &half.shading else {
        panic!("anime");
    };
    assert!(near(&toon.shade, &[0.3, 0.2, 0.2]));
    assert!(near(&toon.outline.expect("a line").color, &[0.5; 3]));
    let both = &now(&model, &[("angry", 1.0), ("sad", 1.0)])[0].1;
    assert!(
        near(&both.color, &[1.0, 0.0, 0.0, 0.0]),
        "never below nothing"
    );
}

#[test]
fn a_face_for_a_material_that_is_not_there_is_let_be() {
    let model = model(vec![face(
        "sad",
        false,
        vec![Paint::Place(7, [0.5; 2], [1.0; 2])],
    )]);
    assert!(now(&model, &[("sad", 1.0)]).is_empty());
}

#[test]
fn both_versions_are_read() {
    let new = read(&json!({
        "materialColorBinds": [
            { "material": 3, "type": "emissionColor", "targetValue": [1.0, 0.5, 0.25, 1.0] },
            { "material": 3, "type": "nonsense", "targetValue": [1.0, 1.0, 1.0, 1.0] },
        ],
        "textureTransformBinds": [{ "material": 4, "offset": [0.5, 0.0] }],
    }));
    let glow = Paint::Tint(3, Tone::Glow, [1.0, 0.5, 0.25, 1.0]);
    assert_eq!(new, [glow, Paint::Place(4, [0.5, 0.0], [1.0, 1.0])]);

    let root = json!({ "materials": [{ "name": "a" }, { "name": "b" }] });
    let root: Root = serde_json::from_value(root).expect("a root");
    let old = read_old(
        &root,
        &json!({ "materialValues": [
            { "materialName": "b", "propertyName": "_MainTex_ST",
              "targetValue": [0.5, 0.25, 0.5, 0.0] },
            { "materialName": "b", "propertyName": "_Color", "targetValue": [1.0, 0.0, 1.0, 0.5] },
            { "materialName": "gone", "propertyName": "_Color", "targetValue": [1, 1, 1, 1] },
        ] }),
    );
    let color = Paint::Tint(1, Tone::Color, [1.0, 0.0, 1.0, 0.5]);
    assert_eq!(old, [Paint::Place(1, [0.5, 0.75], [0.5, 0.25]), color]);
}
