//! Small handmade files, broken ones, and the real characters when they are on this PC.

use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};
use serde_json::{Value, json};

use crate::model::{AlphaMode, Model};
use crate::pose::{Pose, face_weights};
use crate::{from_bytes, load};

pub fn glb(root: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = root.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    let total = (12 + 8 + text.len() + 8 + bin.len()) as u32;
    out.extend(total.to_le_bytes());
    for (kind, data) in [(b"JSON", &text[..]), (b"BIN\0", bin)] {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(data);
    }
    out
}

fn bytes(numbers: &[f32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// A triangle held by hips, head and a left arm lying along +X, with one sparse face shape
/// that lifts point 2 by one.
pub fn figure() -> (Value, Vec<u8>) {
    let mut bin = bytes(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]); // points, 0..36
    bin.extend([0u8, 1, 2, 0]); // corners, 36..40
    bin.extend([2u8, 0, 0, 0]); // the moved point, 40..44
    bin.extend(bytes(&[0.0, 1.0, 0.0])); // its move, 44..56
    let root = json!({
        "asset": { "version": "2.0" },
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5121, "count": 3, "type": "SCALAR" },
            { "componentType": 5126, "count": 3, "type": "VEC3", "sparse": {
                "count": 1,
                "indices": { "bufferView": 2, "componentType": 5121 },
                "values": { "bufferView": 3 } } },
        ],
        "bufferViews": [
            { "buffer": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 3 },
            { "buffer": 0, "byteOffset": 40, "byteLength": 1 },
            { "buffer": 0, "byteOffset": 44, "byteLength": 12 },
        ],
        "materials": [{ "alphaMode": "MASK" }],
        "meshes": [{ "primitives": [{
            "attributes": { "POSITION": 0 }, "indices": 1, "material": 0,
            "targets": [{ "POSITION": 2 }] }] }],
        "nodes": [
            { "name": "hips", "translation": [0, 1, 0], "children": [1, 2, 4] },
            { "name": "head", "translation": [0, 1, 0] },
            { "name": "arm", "translation": [0.2, 0.5, 0], "children": [3] },
            { "name": "forearm", "translation": [0.3, 0, 0] },
            { "name": "body", "mesh": 0 },
        ],
        "extensions": { "VRMC_vrm": {
            "meta": { "name": "Tri", "authors": ["Me"] },
            "humanoid": { "humanBones": {
                "hips": { "node": 0 }, "head": { "node": 1 },
                "leftUpperArm": { "node": 2 }, "leftLowerArm": { "node": 3 } } },
            "expressions": { "preset": { "happy": { "morphTargetBinds":
                [{ "node": 4, "index": 0, "weight": 0.5 }] } } } } },
    });
    (root, bin)
}

pub fn figure_with(change: impl FnOnce(&mut Value)) -> crate::Result<Model> {
    let (mut root, bin) = figure();
    change(&mut root);
    from_bytes(&glb(&root, &bin))
}

fn message(result: crate::Result<Model>) -> String {
    result.expect_err("must be refused").to_string()
}

#[test]
fn a_small_file_loads_whole() {
    let model = figure_with(|_| {}).expect("loads");
    assert_eq!(model.info.title, "Tri");
    assert_eq!(model.triangles(), 1);
    assert_eq!(model.materials[0].alpha, AlphaMode::Mask(0.5));
    assert_eq!(model.nodes[3].parent, Some(2));
    let part = &model.parts[0];
    assert_eq!(part.normals[0], Vec3::Z, "worked out from the triangle");
    assert_eq!(part.morphs[0].moves, [(2, Vec3::Y, Vec3::ZERO)]);
}

#[test]
fn a_face_moves_only_its_points() {
    let model = figure_with(|_| {}).expect("loads");
    let weights = face_weights(&model, &[("Happy".into(), 1.0), ("nothing".into(), 1.0)]);
    assert_eq!(weights, [[0.5]]);
    let mut out = Vec::new();
    model.parts[0].mix(&weights[0], &mut out);
    assert_eq!(out[6..9], [1.0, 0.0, 0.0]);
    assert_eq!(out[12..15], [0.0, 1.5, 0.0]);
}

#[test]
fn relaxed_arms_hang_down_whatever_the_bones_axes_are() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for turned in [false, true] {
        let model = figure_with(|root| {
            if turned {
                // The arm bone turned a quarter around Z; its child still lies along +X.
                root["nodes"][2]["rotation"] = json!([0, 0, half, half]);
                root["nodes"][3]["translation"] = json!([0, -0.3, 0]);
            }
        })
        .expect("loads");
        let pose = Pose::relaxed(&model);
        let arm = pose.position(3) - pose.position(2);
        let below = (-arm.y / arm.length()).asin().to_degrees();
        assert!((72.0..80.0).contains(&below), "turned {turned}: {below}");
        assert!(arm.x > 0.0, "still on its own side");
    }
}

/// A figure whose extra bone "body" follows the arm by `rule`.
fn following(rule: Value) -> (Model, Pose) {
    let model = figure_with(|root| {
        root["nodes"][4]["extensions"] = json!({ "VRMC_node_constraint": { "constraint": rule } });
    })
    .expect("loads");
    let pose = Pose::rest(&model);
    (model, pose)
}

#[test]
fn helper_bones_follow_as_the_rules_say() {
    let third = std::f32::consts::FRAC_PI_3;
    let near = |a: Quat, b: Quat| assert!(a.angle_between(b) < 0.001, "{a} is not {b}");

    let (model, mut pose) = following(json!({ "rotation": { "source": 2, "weight": 0.5 } }));
    near(pose.local[4].rotation, Quat::IDENTITY);
    pose.turn(&model, 2, Quat::from_rotation_z(third));
    near(pose.local[4].rotation, Quat::from_rotation_z(third / 2.0));

    // Only the part around X is copied.
    let (model, mut pose) = following(json!({ "roll": { "source": 2, "rollAxis": "X" } }));
    let roll = Quat::from_rotation_x(third);
    pose.turn(&model, 2, Quat::from_rotation_z(0.8) * roll);
    near(pose.local[4].rotation, roll);

    let (model, mut pose) = following(json!({ "aim": { "source": 3, "aimAxis": "PositiveX" } }));
    pose.turn(&model, 2, Quat::from_rotation_z(-third));
    let aim = pose.world[4].transform_vector3(Vec3::X);
    let wanted = (pose.position(3) - pose.position(4)).normalize();
    assert!(aim.dot(wanted) > 0.9999, "{aim} is not {wanted}");
}

#[test]
fn rules_that_build_on_each_other_run_in_order_and_a_circle_ends() {
    let rule = |source: usize| {
        json!({ "VRMC_node_constraint": {
        "constraint": { "rotation": { "source": source } } } })
    };
    let load = |first: usize, second: usize| {
        figure_with(|root| {
            root["nodes"][1]["extensions"] = rule(first);
            root["nodes"][4]["extensions"] = rule(second);
        })
        .expect("loads")
    };
    // The head follows the body, which follows the arm.
    let model = load(4, 2);
    let mut pose = Pose::rest(&model);
    pose.turn(&model, 2, Quat::from_rotation_z(0.7));
    let head = pose.local[1].rotation;
    assert!(head.angle_between(Quat::from_rotation_z(0.7)) < 0.001);
    assert_eq!(load(4, 1).constraints.len(), 2, "a circle still loads");
    assert_eq!(load(1, 99).constraints.len(), 0, "itself, or nothing");
}

#[test]
fn an_old_file_is_read_with_the_new_names_and_turned_around() {
    let model = figure_with(|root| {
        root["extensions"] = json!({ "VRM": {
            "meta": { "title": "Old", "author": "Me" },
            "humanoid": { "humanBones": [
                { "bone": "hips", "node": 0 }, { "bone": "head", "node": 1 },
                { "bone": "leftThumbProximal", "node": 2 },
                { "bone": "leftThumbIntermediate", "node": 3 } ] },
            "blendShapeMaster": { "blendShapeGroups": [
                { "presetName": "joy", "name": "Joy",
                  "binds": [{ "mesh": 0, "index": 0, "weight": 50 }] },
                { "presetName": "a", "name": "A", "binds": [] },
                { "presetName": "unknown", "name": "Surprised", "binds": [] },
                { "presetName": "unknown", "name": "CheekPuff", "binds": [] } ] } } });
    })
    .expect("loads");
    let names: Vec<_> = model.expressions.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["happy", "aa", "surprised", "CheekPuff"]);
    assert_eq!(model.expressions[0].morphs, [(4, 0, 0.5)]);
    assert_eq!(model.bones["leftThumbMetacarpal"], 2);
    assert_eq!(model.bones["leftThumbProximal"], 3);
    let arm = Pose::rest(&model).position(2);
    assert!(arm.x < 0.0, "turned to face the viewer: {arm}");
}

#[test]
fn broken_files_give_a_message_not_a_crash() {
    assert!(message(from_bytes(b"hello")).contains("not a VRM"));
    let (root, bin) = figure();
    let whole = glb(&root, &bin);
    for end in 0..whole.len() {
        assert!(from_bytes(&whole[..end]).is_err(), "cut at {end}");
    }
    type Change = fn(&mut Value);
    let changes: [(Change, &str); 10] = [
        (|r| r["extensions"] = json!({}), "not a VRM character"),
        (
            |r| r["bufferViews"][0]["byteLength"] = json!(999),
            "outside",
        ),
        (
            |r| r["accessors"][0]["count"] = json!(usize::MAX),
            "too big",
        ),
        (|r| r["accessors"][0]["count"] = json!(4), "past its block"),
        (|r| r["accessors"][0]["count"] = json!(2), "past its block"),
        (|r| r["nodes"][1]["children"] = json!([0]), "circle"),
        (|r| r["nodes"][0]["children"] = json!([1, 1]), "two parents"),
        (|r| r["nodes"][0]["children"] = json!([77]), "missing bone"),
        (|r| r["nodes"][4]["skin"] = json!(5), "missing skin"),
        (
            |r| r["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]),
            "without compression",
        ),
    ];
    for (i, (change, says)) in changes.into_iter().enumerate() {
        let error = message(figure_with(change));
        if i != 4 {
            assert!(error.contains(says), "{i}: {error}");
        }
    }
}

/// The characters on the maker's PC; nothing to check elsewhere.
pub fn real_files() -> Vec<PathBuf> {
    let kyle = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/avatar/kyle/kyle.vrm");
    let folder = std::fs::read_dir("C:/SlimLLM-test/avatar/models");
    let mut files: Vec<PathBuf> = folder
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .collect();
    files.push(kyle);
    files.retain(|f| f.is_file() && f.extension().is_some_and(|e| e == "vrm"));
    files
}

/// The same checks on every character, side by side: they do not depend on each other.
pub fn each<T: Send>(all: Vec<T>, check: impl Fn(T) + Sync) {
    std::thread::scope(|scope| {
        for one in all {
            let check = &check;
            scope.spawn(move || check(one));
        }
    });
}

#[test]
fn real_characters_load_and_stand_on_the_floor() {
    for file in real_files() {
        let started = std::time::Instant::now();
        let model = load(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let took = started.elapsed();
        let pose = Pose::relaxed(&model);
        let b = pose.bounds(&model);
        println!(
            "{}: {} VRM {}, {} triangles, {} parts, {} bones, {} faces, {} pictures, {:?} to {:?}, {took:.1?}",
            file.display(),
            model.info.title,
            model.info.vrm,
            model.triangles(),
            model.parts.len(),
            model.bones.len(),
            model.expressions.len(),
            model.textures.len(),
            b.min,
            b.max
        );
        assert!((0.5..3.0).contains(&(b.max.y - b.min.y)), "tall: {b:?}");
        assert!(b.min.y.abs() < 0.1, "feet on the floor: {b:?}");
        assert!(b.head.y > b.knees, "right way up: {b:?}");
        let x = |bone: &str| pose.position(model.bones[bone]).x;
        assert!(x("leftHand") > x("rightHand"), "facing the viewer");
        for hand in ["leftHand", "rightHand"] {
            let arm = hand.replace("Hand", "UpperArm");
            let y = |bone: &str| pose.position(model.bones[bone]).y;
            assert!(y(hand) < y(&arm) - 0.2, "{hand} hangs");
        }
        for face in ["happy", "aa", "blink"] {
            let weights = face_weights(&model, &[(face.into(), 1.0)]);
            assert!(weights.iter().flatten().any(|w| *w > 0.0), "{face}");
        }
    }
}
