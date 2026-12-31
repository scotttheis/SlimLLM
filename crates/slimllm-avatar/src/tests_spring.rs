//! Hair and cloth: hanging, swinging, settling, and staying out of the legs.

use glam::Vec3;
use serde_json::{Value, json};

use crate::model::Model;
use crate::pose::Pose;
use crate::spring::{STEP, Swing, Travel};
use crate::tests::{figure_with, real_files};

/// The test figure with a chain of three bones (5, 6, 7) sticking out to the side of its
/// hips, 0.2 each.
fn coat(change: impl FnOnce(&mut Value)) -> Model {
    figure_with(|root| {
        root["nodes"][0]["children"] = json!([1, 2, 4, 5]);
        let nodes = root["nodes"].as_array_mut().unwrap();
        nodes.push(json!({ "translation": [0.2, 0, 0], "children": [6] }));
        nodes.push(json!({ "translation": [0.2, 0, 0], "children": [7] }));
        nodes.push(json!({ "translation": [0.2, 0, 0] }));
        let joint =
            |node: usize| json!({ "node": node, "stiffness": 0.5, "gravityPower": 0.5, "dragForce": 0.5 });
        root["extensions"]["VRMC_springBone"] = json!({
            "springs": [{ "joints": [joint(5), joint(6), { "node": 7 }] }],
        });
        change(root);
    })
    .expect("loads")
}

fn long(pose: &Pose) -> [f32; 2] {
    let at = |node| pose.position(node);
    [at(5).distance(at(6)), at(6).distance(at(7))]
}

#[test]
fn cloth_hangs_down_and_what_has_no_weight_keeps_its_shape() {
    let model = coat(|_| {});
    let mut pose = Pose::rest(&model);
    Swing::settled(&model, &mut pose);
    // Gravity counts four times: 0.5 out against 2 down for the first bone.
    let first = pose.position(6) - pose.position(5);
    assert!((first.x / -first.y - 0.25).abs() < 0.01, "{first}");
    assert!(pose.position(7).y < 0.61, "the second hangs straighter");
    let light = coat(|root| {
        for joint in root["extensions"]["VRMC_springBone"]["springs"][0]["joints"]
            .as_array_mut()
            .unwrap()
        {
            joint["gravityPower"] = json!(0);
        }
    });
    let rest = Pose::rest(&light);
    let mut pose = rest.clone();
    Swing::settled(&light, &mut pose);
    assert!(pose.position(7).distance(rest.position(7)) < 1e-3);
}

#[test]
fn moved_it_trails_behind_swings_on_and_settles() {
    let model = coat(|_| {});
    let mut pose = Pose::rest(&model);
    let mut swing = Swing::settled(&model, &mut pose);
    let hanging = pose.position(7);
    let push = Travel {
        along: Vec3::X * 0.05,
        turn: 0.0,
    };
    for _ in 0..10 {
        swing.step(&model, &mut pose, STEP, push);
        for part in long(&pose) {
            assert!((part - 0.2).abs() < 1e-4, "bones keep their length: {part}");
        }
    }
    assert!(pose.position(7).x < hanging.x - 0.1, "behind");
    let mut furthest = f32::MIN;
    for _ in 0..90 {
        swing.step(&model, &mut pose, STEP, Travel::default());
        furthest = furthest.max(pose.position(7).x);
    }
    assert!(furthest > hanging.x + 0.02, "swings on past the middle");
    for _ in 0..300 {
        swing.step(&model, &mut pose, STEP, Travel::default());
    }
    // Only the breeze is left.
    assert!(pose.position(7).distance(hanging) < 0.12);
}

#[test]
fn turned_around_it_stays_behind_in_the_room() {
    let model = coat(|_| {});
    let mut pose = Pose::rest(&model);
    let mut swing = Swing::settled(&model, &mut pose);
    let turn = Travel {
        along: Vec3::ZERO,
        turn: 0.15,
    };
    for _ in 0..6 {
        swing.step(&model, &mut pose, STEP, turn);
    }
    // To its left is from +X towards -Z; the cloth lags on the other side.
    assert!(pose.position(7).z > 0.03, "{}", pose.position(7));
}

#[test]
fn legs_push_it_aside() {
    let ball = |shape: Value| {
        coat(|root| {
            let springs = &mut root["extensions"]["VRMC_springBone"];
            springs["colliders"] = json!([{ "node": 99 }, { "node": 0, "shape": shape }]);
            springs["colliderGroups"] = json!([{ "colliders": [0, 1, 7] }]);
            springs["springs"][0]["colliderGroups"] = json!([0, 3]);
        })
    };
    let low = Vec3::new(0.28, 0.65, 0.0);
    for shape in [
        json!({ "sphere": { "offset": [0.28, -0.35, 0], "radius": 0.15 } }),
        json!({ "capsule": { "offset": [0.28, -0.35, 0], "tail": [0.28, -0.9, 0], "radius": 0.15 } }),
    ] {
        let model = ball(shape);
        let mut pose = Pose::rest(&model);
        let mut swing = Swing::settled(&model, &mut pose);
        for _ in 0..200 {
            swing.step(&model, &mut pose, STEP, Travel::default());
            let away = pose.position(7).distance(low);
            assert!(away > 0.145, "{away}");
        }
    }
}

#[test]
fn old_files_name_only_the_first_bone() {
    let old = |change: fn(&mut Value)| {
        coat(|root| {
            root["extensions"] = json!({ "VRM": {
                "humanoid": { "humanBones": [
                    { "bone": "hips", "node": 0 }, { "bone": "head", "node": 1 }] },
                "secondaryAnimation": {
                    "boneGroups": [{ "bones": [5, 50], "stiffiness": 0.75, "center": -1,
                        "gravityPower": 0, "dragForce": 0.4, "hitRadius": 0.02,
                        "colliderGroups": [0], "gravityDir": { "x": 0, "y": -1, "z": 0 } }],
                    "colliderGroups": [{ "node": 0, "colliders": [
                        { "offset": { "x": 0, "y": 0.1, "z": 0.2 }, "radius": 0.1 }] }] } } });
            change(root);
        })
    };
    let springs = old(|_| {}).springs;
    let nodes: Vec<_> = springs.joints.iter().map(|joint| joint.node).collect();
    assert_eq!(nodes, [5, 6, 7], "the last one swings too");
    assert_eq!(springs.joints[0].stiffness, 0.75);
    assert_eq!(springs.joints[0].center, None);
    assert!((springs.joints[2].tail - Vec3::X * 0.07).length() < 1e-6);
    assert_eq!(springs.colliders[0].from, Vec3::new(0.0, 0.1, -0.2));
    let nonsense = old(|root| root["extensions"]["VRM"]["secondaryAnimation"] = json!([7]));
    assert!(nonsense.springs.joints.is_empty());
}

#[test]
fn nothing_makes_it_explode() {
    let mut models = vec![coat(|_| {})];
    models.extend(real_files().iter().map(|file| crate::load(file).unwrap()));
    for model in &models {
        let name = &model.info.title;
        let rest = Pose::relaxed(model);
        let mut pose = rest.clone();
        let mut swing = Swing::settled(model, &mut pose);
        for (at, joint) in model.springs.joints.iter().enumerate() {
            let away = pose
                .position(joint.node)
                .distance(rest.position(joint.node));
            assert!(away < 0.02, "{name}: joint {at} does not stay settled");
        }
        let far = |x: f32| Travel {
            along: Vec3::new(x, -x, 0.0),
            turn: x,
        };
        for (seconds, push) in [
            (9999.0, far(0.0)),
            (0.0, far(50.0)),
            (0.03, far(-900.0)),
            (0.001, far(f32::NAN)),
            (0.03, far(1.0)),
        ] {
            swing.step(model, &mut pose, seconds, push);
            assert!(pose.world.iter().all(|place| place.is_finite()), "{name}");
        }
        for _ in 0..600 {
            swing.step(model, &mut pose, STEP, Travel::default());
        }
        for joint in &model.springs.joints {
            let away = pose
                .position(joint.node)
                .distance(rest.position(joint.node));
            assert!(away < 0.25, "{name}: {} is {away} off", joint.node);
        }
    }
}
