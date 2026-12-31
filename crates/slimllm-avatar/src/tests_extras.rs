use glam::{Mat4, Vec3};
use serde_json::{Value, json};

use crate::fingers::{Thumb, fingers};
use crate::model::Model;
use crate::order::quat;
use crate::pose::Pose;
use crate::soft::{Moment, Soft};
use crate::tests::figure_with;

/// The small figure with a left hand whose little finger points 25 degrees aside, a twist bone
/// and a pectoral.
fn handy() -> Model {
    figure_with(|root| {
        let nodes = root["nodes"].as_array_mut().expect("nodes");
        let mut add = |name: &str, at: [f32; 3], parent: usize| {
            let new = nodes.len();
            nodes.push(json!({ "name": name, "translation": at }));
            let children = nodes[parent]["children"].take();
            let mut children = children.as_array().cloned().unwrap_or_default();
            children.push(Value::from(new));
            nodes[parent]["children"] = Value::from(children);
            new
        };
        let mut bones = Vec::new();
        let hand = add("leftHand", [0.25, 0.0, 0.0], 3);
        bones.push(("leftHand", hand));
        for (name, z, aside) in [
            ("Index", 0.03, 0.0),
            ("Middle", 0.0, 0.0),
            ("Little", -0.03, -0.47),
        ] {
            let mut parent = hand;
            for (joint, at) in ["Proximal", "Intermediate", "Distal"].into_iter().zip([
                [0.08, 0.0, z],
                [0.03, 0.0, 0.03 * aside],
                [0.02, 0.0, 0.02 * aside],
            ]) {
                let own: &str = Box::leak(format!("left{name}{joint}").into_boxed_str());
                parent = add(own, at, parent);
                bones.push((own, parent));
            }
        }
        add("leftLowerArmTwist", [0.15, 0.0, 0.0], 3);
        add("leftPectoral", [0.1, 0.3, 0.05], 0);
        let human = &mut root["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"];
        for (name, node) in bones {
            human[name] = json!({ "node": node });
        }
    })
    .expect("loads")
}

fn node(model: &Model, name: &str) -> usize {
    model
        .nodes
        .iter()
        .position(|node| node.name == name)
        .expect(name)
}

#[test]
fn a_finger_that_points_aside_curls_along_itself() {
    let model = handy();
    let mut pose = Pose::rest(&model);
    let [root, tip] = ["leftLittleProximal", "leftLittleDistal"].map(|name| node(&model, name));
    let along = pose.position(tip) - pose.position(root);
    for (name, turn) in fingers(&model, ("left", 1.0), ([0.6; 4], 0.0, Thumb::Beside)) {
        pose.lean(model.bones[&name], turn);
    }
    pose.update(&model);
    let now = pose.position(tip) - pose.position(root);
    assert!(now.y < -0.01, "towards the palm: {now}");
    // It stays in the plane of the finger and the palm.
    let aside = along.cross(Vec3::Y).normalize();
    assert!(now.dot(aside).abs() < 1e-4, "{}", now.dot(aside));
}

#[test]
fn a_collarbone_follows_its_arm_and_the_arm_still_points_where_told() {
    let model = figure_with(|root| {
        let nodes = root["nodes"].as_array_mut().expect("nodes");
        let shoulder = nodes.len();
        nodes.push(json!({ "name": "s", "translation": [0.05, 0.5, 0], "children": [2] }));
        nodes[2]["translation"] = json!([0.15, 0.0, 0.0]);
        nodes[0]["children"] = json!([1, shoulder, 4]);
        root["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["leftShoulder"] =
            json!({ "node": shoulder });
    })
    .expect("loads");
    let [shoulder, upper, lower] =
        ["leftShoulder", "leftUpperArm", "leftLowerArm"].map(|name| model.bones[name]);
    let mut pose = Pose::rest(&model);
    let rest = pose.position(upper);
    for (angle, rises) in [(1.0_f32, true), (-1.0, false)] {
        let before = pose.local[shoulder].rotation;
        pose = Pose::rest(&model);
        pose.turn(&model, upper, glam::Quat::from_rotation_z(angle));
        let way = (pose.position(lower) - pose.position(upper)).normalize();
        assert!((way.y - angle.sin()).abs() < 0.01, "the arm points {way:?}");
        assert_eq!(pose.position(upper).y > rest.y, rises);
        assert!(before.angle_between(pose.local[shoulder].rotation) < 1.0e-3);
    }
}

#[test]
fn a_twist_bone_takes_half_of_the_wrists_turning() {
    let model = handy();
    let mut pose = Pose::rest(&model);
    let [hand, twist] = ["leftHand", "leftLowerArmTwist"].map(|name| node(&model, name));
    pose.turn(&model, hand, quat([60.0, 0.0, 0.0]));
    let turned = pose.local[twist].rotation.to_axis_angle();
    assert!((turned.1.to_degrees() - 30.0).abs() < 0.5, "{turned:?}");
    assert!(turned.0.x.abs() > 0.99, "{turned:?}");
}

#[test]
fn the_chest_gives_when_jerked_and_settles() {
    let model = handy();
    let rest = Pose::rest(&model);
    let chest = node(&model, "leftPectoral");
    let mut soft = Soft::default();
    let mut step = |height: f32| {
        let mut pose = rest.clone();
        let moment = Moment {
            seconds: 1.0 / 60.0,
            stands: Mat4::from_translation(Vec3::Y * height),
            air: 0.0,
            weight: 0.0,
            clock: 0.0,
            swings: true,
            sways: false,
        };
        soft.step(&model, &mut pose, &moment);
        let turn = pose.local[chest].rotation;
        turn.angle_between(rest.local[chest].rotation).to_degrees()
    };
    assert!(step(0.0) < 0.01);
    let jerked = step(0.05);
    assert!(jerked > 1.0 && jerked < 12.1, "{jerked}");
    let mut last = jerked;
    for _ in 0..180 {
        last = step(0.05);
    }
    assert!(last < 0.1, "{last}");
}
