//! Standing at ease: arms, hands and fingers.

use glam::Vec3;
use serde_json::json;

use crate::model::Model;
use crate::pose::Pose;
use crate::tests::{figure_with, real_files};

fn at(model: &Model, pose: &Pose, bone: &str) -> Vec3 {
    pose.position(model.bones[bone])
}

/// Degrees between the first and the last piece of a finger.
fn curl(model: &Model, pose: &Pose, finger: &str) -> f32 {
    let [a, b, c] = ["Proximal", "Intermediate", "Distal"]
        .map(|joint| at(model, pose, &format!("{finger}{joint}")));
    (b - a).angle_between(c - b).to_degrees()
}

#[test]
fn hands_hang_half_open_and_not_as_mirror_images() {
    for file in real_files() {
        let model = crate::load(&file).unwrap();
        let name = &model.info.title;
        let (rest, pose) = (Pose::rest(&model), Pose::relaxed(&model));
        for (side, out) in [("left", 1.0), ("right", -1.0)] {
            let [shoulder, elbow, hand, knuckle] =
                ["UpperArm", "LowerArm", "Hand", "MiddleProximal"]
                    .map(|bone| at(&model, &pose, &format!("{side}{bone}")));
            assert!(hand.y < elbow.y && elbow.y < shoulder.y, "{name}: {side}");
            assert!((hand.x - shoulder.x) * out > -0.02, "{name}: in the body");
            assert!(hand.z > elbow.z, "{name}: the elbow bends forward");
            assert!(knuckle.y < hand.y, "{name}: the hand hangs");
            let [index, little] = ["Index", "Little"].map(|finger| {
                let finger = format!("{side}{finger}");
                curl(&model, &pose, &finger) - curl(&model, &rest, &finger)
            });
            assert!(index > 8.0 && little > index, "{name}: {index} {little}");
            // Towards the body, where the palm is.
            let tip = at(&model, &pose, &format!("{side}MiddleDistal"));
            assert!((tip.x - knuckle.x) * out < 0.0, "{name}: {side} palm");
        }
        let [left, right] = ["leftHand", "rightHand"].map(|hand| at(&model, &pose, hand));
        let mirrored = Vec3::new(-right.x, right.y, right.z);
        assert!(left.distance(mirrored) > 0.01, "{name}");
    }
}

#[test]
fn arms_stay_beside_wide_clothes() {
    // The figure's triangle is its skirt, at the height of the hand.
    let away = |wide: f32| {
        let model = figure_with(|root| {
            root["nodes"][3]["children"] = json!([5]);
            let nodes = root["nodes"].as_array_mut().unwrap();
            nodes.push(json!({ "translation": [0.3, 0, 0] }));
            nodes[4]["translation"] = json!([0, -0.05, 0.06]);
            nodes[4]["scale"] = json!([wide, 0.01, 1]);
            let bones = &mut root["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"];
            bones["leftHand"] = json!({ "node": 5 });
        })
        .expect("loads");
        at(&model, &Pose::relaxed(&model), "leftHand")
    };
    let (slim, wide) = (away(0.1), away(0.35));
    assert!(wide.x > 0.35, "{wide} is in the skirt");
    assert!(wide.x > slim.x + 0.02, "{slim} {wide}");
}
