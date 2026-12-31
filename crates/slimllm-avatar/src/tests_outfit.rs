//! Outfits: clothes from another file on a loaded character.

use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};

use crate::look::{Look, part_name};
use crate::model::{Model, Part};
use crate::pose::Pose;
use crate::tests::{figure, figure_with, glb};
use crate::{add_hammer, add_outfit, from_bytes};

/// A one-pixel picture.
fn picture() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let one = image::RgbaImage::from_pixel(1, 1, [9, 8, 7, 255].into());
    one.write_to(&mut out, image::ImageFormat::Png)
        .expect("a picture");
    out.into_inner()
}

/// The figure held by a skin of all its bones, with a picture on it.
fn skinned() -> (Value, Vec<u8>) {
    let (mut root, mut bin) = figure();
    // Point 0 on the hips, 1 on the forearm, 2 on the head.
    bin.extend([0u8, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0]); // 56..68
    for _ in 0..3 {
        bin.extend([255u8, 0, 0, 0]); // 68..80
    }
    let binds = [[0.0, -1.0], [0.0, -2.0], [-0.2, -1.5], [-0.5, -1.5]];
    for [x, y] in binds {
        let bind = Mat4::from_translation(Vec3::new(x, y, 0.0));
        bin.extend(bind.to_cols_array().iter().flat_map(|n| n.to_le_bytes())); // 80..336
    }
    let picture = picture();
    bin.extend(&picture); // 336..
    let mut add = |list: &str, more: Value| {
        let list = root[list].as_array_mut().expect("a list");
        list.extend(more.as_array().expect("a list").clone());
    };
    add(
        "bufferViews",
        json!([
            { "buffer": 0, "byteOffset": 56, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 68, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 80, "byteLength": 256 },
            { "buffer": 0, "byteOffset": 336, "byteLength": picture.len() },
        ]),
    );
    add(
        "accessors",
        json!([
            { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
            { "bufferView": 5, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4" },
            { "bufferView": 6, "componentType": 5126, "count": 4, "type": "MAT4" },
        ]),
    );
    root["images"] = json!([{ "bufferView": 7 }]);
    root["textures"] = json!([{ "source": 0 }]);
    root["materials"] = json!([{ "name": "cloth",
        "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } }]);
    root["skins"] = json!([{ "joints": [0, 1, 2, 3], "inverseBindMatrices": 5 }]);
    root["nodes"][4]["skin"] = json!(0);
    let attributes = &mut root["meshes"][0]["primitives"][0]["attributes"];
    attributes["JOINTS_0"] = json!(3);
    attributes["WEIGHTS_0"] = json!(4);
    (root, bin)
}

pub(crate) fn person() -> Model {
    let (root, bin) = skinned();
    from_bytes(&glb(&root, &bin)).expect("loads")
}

/// A shirt for the figure, as a file of its own.
pub(crate) fn shirt(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let (mut root, bin) = skinned();
    root["extensions"] = json!({});
    root["nodes"][4]["name"] = json!("shirt");
    change(&mut root);
    glb(&root, &bin)
}

/// Where the points of a part are.
fn places(model: &Model, pose: &Pose, part: &Part) -> Vec<Vec3> {
    let joints: Vec<Mat4> = pose.joints(model, part).collect();
    let held = part.joints.iter().zip(&part.weights);
    let points = part.positions.iter().zip(held);
    points
        .map(|(point, (at, much))| {
            let each = at.iter().zip(much).filter(|(_, much)| **much > 0.0);
            each.map(|(at, much)| *much * joints[usize::from(*at)].transform_point3(*point))
                .sum()
        })
        .collect()
}

fn hidden(look: &Look) -> Vec<usize> {
    look.hidden().iter().copied().collect()
}

#[test]
fn clothes_go_where_the_body_goes() {
    let mut model = person();
    let before = Pose::rest(&model).bounds(&model);
    assert_eq!(add_outfit(&mut model, "Yoga", &shirt(|_| {})).ok(), Some(0));
    assert_eq!(model.skins.len(), 1, "the same skin is shared");
    assert_eq!(model.nodes.len(), model.order.len());
    assert_eq!(part_name(&model, 1), "Yoga shirt");
    let part = &model.parts[1];
    assert_eq!((part.outfit, part.prop), (Some(0), false));
    assert!(part.morphs.is_empty(), "no face shapes");
    assert_eq!(model.parts[0].morphs.len(), 1);

    let mut pose = Pose::rest(&model);
    pose.turn(&model, 2, Quat::from_rotation_z(0.8));
    let [body, cloth] = [0, 1].map(|at| places(&model, &pose, &model.parts[at]));
    assert_eq!(body, cloth);
    // Far away, so it would show if it counted.
    model.parts[1].positions[0] = Vec3::splat(50.0);
    assert_eq!(Pose::rest(&model).bounds(&model), before);
}

#[test]
fn only_the_worn_outfit_is_seen() {
    let mut model = person();
    add_hammer(&mut model);
    let own = model.parts.len();
    add_outfit(&mut model, "Yoga", &shirt(|_| {})).expect("fits");
    add_outfit(&mut model, "Pajamas", &shirt(|_| {})).expect("fits");
    let (yoga, pajamas) = (own, own + 1);

    let mut look = Look::default();
    assert!(look.wear(&model, None, &[]).is_empty());
    assert_eq!(hidden(&look), [yoga, pajamas], "Everyday");

    // Her own part, one she does not have, and one that is only in an outfit.
    let hide = ["BODY", "cape", "Yoga shirt"].map(String::from);
    assert_eq!(look.wear(&model, Some(0), &hide), ["cape", "Yoga shirt"]);
    assert_eq!(hidden(&look), [0, pajamas]);
    assert!(look.is_hidden(0) && !look.is_hidden(yoga));

    // What the user hid is on top of that, and showing everything does not undress her.
    look.show(&model, &["Yoga shirt".into()], false)
        .expect("a part");
    assert_eq!(hidden(&look), [0, yoga, pajamas]);
    assert_eq!(hidden(&look.fresh()), [0, pajamas], "keeps the outfit");
    look.show(&model, &["all".into()], true).expect("all parts");
    assert_eq!(hidden(&look), [0, pajamas]);

    look.show(&model, &["body".into()], false).expect("a part");
    look.wear(&model, None, &[]);
    assert_eq!(hidden(&look), [0, yoga, pajamas], "still told to hide it");
    assert_eq!(hidden(&look.fresh()), [yoga, pajamas]);
}

#[test]
fn every_outfit_has_its_own_pictures_and_materials() {
    let mut model = person();
    for number in 0..2 {
        let file = shirt(|_| {});
        assert_eq!(add_outfit(&mut model, "One", &file).ok(), Some(number));
    }
    assert_eq!((model.materials.len(), model.textures.len()), (3, 3));
    for (at, part) in model.parts.iter().enumerate() {
        assert_eq!(part.material, Some(at));
        let picture = model.materials[at].color_texture;
        assert_eq!(picture.map(|picture| picture.texture), Some(at));
    }
}

#[test]
fn clothes_are_lit_like_the_body() {
    let anime = |root: &mut Value| {
        root["materials"][0]["extensions"] =
            json!({ "VRMC_materials_mtoon": { "specVersion": "1.0" } });
    };
    let mut real = person();
    add_outfit(&mut real, "Yoga", &shirt(anime)).expect("fits");
    assert!(real.materials[1].toon().is_none());

    let (mut root, bin) = skinned();
    anime(&mut root);
    let mut drawn = from_bytes(&glb(&root, &bin)).expect("loads");
    add_outfit(&mut drawn, "Yoga", &shirt(anime)).expect("fits");
    assert!(drawn.materials[1].toon().is_some());
}

#[test]
fn a_bone_nobody_uses_may_be_missing() {
    let mut model = person();
    let file = shirt(|root| {
        // No point hangs on the upper arm.
        root["nodes"][2]["name"] = json!("wing");
    });
    add_outfit(&mut model, "Yoga", &file).expect("only a bone nobody uses is missing");
    assert_eq!((model.skins.len(), model.parts[1].skin), (2, Some(1)));
    let pose = Pose::rest(&model);
    let [body, cloth] = [0, 1].map(|at| places(&model, &pose, &model.parts[at]));
    assert_eq!(body, cloth);
}

#[test]
fn a_wrong_file_changes_nothing() {
    let mut model = person();
    let before = format!("{model:?}");
    let good = shirt(|_| {});
    let cases = [
        (
            shirt(|root| root["nodes"][3]["name"] = json!("tail")),
            "made for another character: it has no bone named tail",
        ),
        (
            shirt(|root| root["nodes"][0]["translation"] = json!([0, 1.03, 0])),
            "made for another body",
        ),
        (good[..good.len() - 8].to_vec(), "incomplete"),
        (
            shirt(|root| root["bufferViews"][7]["byteLength"] = json!(20)),
            "cannot be read",
        ),
        (
            shirt(|root| root["meshes"] = json!([{ "primitives": [] }])),
            "no clothes",
        ),
        (
            shirt(|root| {
                root["nodes"][4]
                    .as_object_mut()
                    .expect("a node")
                    .remove("skin");
            }),
            "not held by any bones",
        ),
    ];
    for (file, says) in cases {
        let error = add_outfit(&mut model, "Yoga", &file).expect_err(says);
        assert!(error.to_string().contains(says), "{error}");
        assert_eq!(format!("{model:?}"), before, "{says}");
    }
    // Two centimetres are allowed.
    let near = shirt(|root| root["nodes"][0]["translation"] = json!([0, 1.015, 0]));
    add_outfit(&mut model, "Yoga", &near).expect("near enough");
    // A figure without any skin can wear clothes too.
    let mut plain = figure_with(|_| {}).expect("loads");
    add_outfit(&mut plain, "Yoga", &good).expect("fits");
    assert_eq!(plain.skins.len(), 1);
}

/// The outfit on the real body lies where it does in the character it was cut from.
#[test]
#[ignore = "needs CLOSET_BODY, CLOSET_FULL and CLOSET_OUTFIT"]
fn real_clothes_sit_as_in_the_finished_character() {
    let file = |name: &str| std::fs::read(std::env::var(name).expect(name)).expect(name);
    let mut body = from_bytes(&file("CLOSET_BODY")).expect("the body");
    let full = from_bytes(&file("CLOSET_FULL")).expect("the finished character");
    let (own, skins) = (body.parts.len(), body.skins.len());
    let bounds = Pose::rest(&body).bounds(&body);
    add_outfit(&mut body, "Outfit", &file("CLOSET_OUTFIT")).expect("fits");
    assert_eq!(body.skins.len(), skins, "the same skin");
    assert_eq!(Pose::rest(&body).bounds(&body), bounds);

    let squat = [
        ("leftUpperLeg", Vec3::new(-1.4, 0.0, 0.2)),
        ("rightUpperLeg", Vec3::new(-1.4, 0.0, -0.2)),
        ("leftLowerLeg", Vec3::new(1.9, 0.0, 0.0)),
        ("rightLowerLeg", Vec3::new(1.9, 0.0, 0.0)),
        ("leftUpperArm", Vec3::new(0.0, -1.3, 0.0)),
        ("rightUpperArm", Vec3::new(0.0, 1.3, 0.0)),
    ];
    let stride = [
        ("hips", Vec3::new(0.1, 0.4, 0.0)),
        ("spine", Vec3::new(0.3, -0.3, 0.1)),
        ("leftUpperLeg", Vec3::new(-0.9, 0.0, 0.0)),
        ("leftLowerLeg", Vec3::new(1.0, 0.0, 0.0)),
        ("rightUpperLeg", Vec3::new(0.5, 0.0, 0.0)),
        ("rightLowerLeg", Vec3::new(0.7, 0.0, 0.0)),
        ("leftUpperArm", Vec3::new(0.0, 0.0, -1.2)),
        ("rightUpperArm", Vec3::new(0.0, 0.0, 1.2)),
        ("leftLowerArm", Vec3::new(0.0, -1.5, 0.0)),
    ];
    let reach = [
        ("chest", Vec3::new(0.0, 0.3, 0.2)),
        ("leftShoulder", Vec3::new(0.0, 0.0, 0.3)),
        ("leftUpperArm", Vec3::new(0.0, 0.0, 1.3)),
        ("rightUpperArm", Vec3::new(0.0, 0.0, -1.3)),
        ("rightLowerArm", Vec3::new(0.0, 2.0, 0.0)),
        ("leftUpperLeg", Vec3::new(0.0, 0.0, 0.8)),
        ("rightLowerLeg", Vec3::new(1.5, 0.0, 0.0)),
    ];
    let poses: [(&str, &[(&str, Vec3)]); 4] = [
        ("rest", &[]),
        ("squat", &squat),
        ("stride", &stride),
        ("reach", &reach),
    ];
    let mut largest = 0.0_f32;
    for (name, turns) in poses {
        let posed = |model: &Model| {
            let mut pose = Pose::rest(model);
            for (bone, by) in turns {
                pose.turn(model, model.bones[*bone], Quat::from_scaled_axis(*by));
            }
            pose
        };
        let (one, two) = (posed(&body), posed(&full));
        let still = Pose::rest(&body);
        let (mut most, mut count, mut moved) = (0.0_f32, 0, 0.0_f32);
        for at in own..body.parts.len() {
            let part = &body.parts[at];
            let material = |model: &Model, part: &Part| {
                let material = part.material.expect("a material");
                model.materials[material].name.clone()
            };
            let wanted = material(&body, part);
            // Several pieces can share a material, so the triangles tell them apart.
            let mut same = full.parts.iter();
            let same = same
                .find(|other| material(&full, other) == wanted && other.indices == part.indices);
            let same = same.expect("the same piece");
            let (here, there) = (places(&body, &one, part), places(&full, &two, same));
            assert_eq!(here.len(), there.len());
            for (a, b) in here.iter().zip(&there) {
                most = most.max(a.distance(*b));
            }
            for (a, b) in here.iter().zip(places(&body, &still, part)) {
                moved = moved.max(a.distance(b));
            }
            count += here.len();
        }
        println!(
            "{name}: {count} points, largest distance {:.6} mm, moved up to {moved:.2} m",
            most * 1000.0
        );
        assert!(turns.is_empty() || moved > 0.2, "{name} bends her");
        largest = largest.max(most);
    }
    println!("largest distance of all: {:.6} mm", largest * 1000.0);
    assert!(largest <= 1e-4);
}
