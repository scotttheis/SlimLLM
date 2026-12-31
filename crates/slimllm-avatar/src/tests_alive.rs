//! Breathing, blinking and eyes that follow.

use glam::{Quat, Vec3};
use serde_json::{Value, json};

use crate::Idle;
use crate::lookat::{self, LookAt, Range};
use crate::model::Model;
use crate::pose::Pose;
use crate::tests::{each, figure_with, real_files};

const FRAME: f32 = 1.0 / 30.0;
/// Far in front, level with the eyes of `with_eyes`.
const AHEAD: Vec3 = Vec3::new(0.0, 2.05, 100.0);

/// The test figure with eyes, whose own axes point anywhere, 0.05 above the head bone.
fn with_eyes(change: impl FnOnce(&mut Value)) -> Model {
    figure_with(|root| {
        root["nodes"][1]["children"] = json!([5, 6]);
        let nodes = root["nodes"].as_array_mut().unwrap();
        nodes.push(json!({ "translation": [0.03, 0.05, 0.1], "rotation": [0.5, 0.5, 0.5, 0.5] }));
        nodes.push(json!({ "translation": [-0.03, 0.05, 0.1], "rotation": [0, 0.6, 0, 0.8] }));
        let vrm = &mut root["extensions"]["VRMC_vrm"];
        vrm["humanoid"]["humanBones"]["leftEye"] = json!({ "node": 5 });
        vrm["humanoid"]["humanBones"]["rightEye"] = json!({ "node": 6 });
        change(vrm);
    })
    .expect("loads")
}

/// Where an eye points, in degrees to the character's left and down.
fn eye(model: &Model, pose: &Pose, name: &str) -> [f32; 2] {
    let node = model.bones[name];
    let rotation = |pose: &Pose| pose.world[node].to_scale_rotation_translation().1;
    let turn = rotation(pose) * rotation(&Pose::rest(model)).inverse();
    let to = turn * Vec3::Z;
    [to.x.atan2(to.z).to_degrees(), (-to.y).asin().to_degrees()]
}

fn near(a: [f32; 2], b: [f32; 2]) {
    let off = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
    assert!(off < 0.1, "{a:?} is not {b:?}");
}

#[test]
fn eye_bones_turn_within_the_files_limits() {
    let model = with_eyes(|vrm| {
        vrm["lookAt"] = json!({
            "type": "bone", "offsetFromHeadBone": [0, 0.05, 0],
            "rangeMapHorizontalInner": { "inputMaxValue": 60, "outputScale": 6 },
            "rangeMapHorizontalOuter": { "inputMaxValue": 60, "outputScale": 12 },
            "rangeMapVerticalDown": { "inputMaxValue": 0, "outputScale": 5 },
            "rangeMapVerticalUp": { "inputMaxValue": 30, "outputScale": 9 },
        });
    });
    let rest = Pose::rest(&model);
    let looking = |at: [f32; 2]| {
        let mut pose = rest.clone();
        assert!(lookat::apply(&model, &rest, &mut pose, at).is_empty());
        [
            eye(&model, &pose, "leftEye"),
            eye(&model, &pose, "rightEye"),
        ]
    };
    let [left, right] = looking([30.0, 0.0]);
    near(left, [6.0, 0.0]);
    near(right, [3.0, 0.0]);
    let [left, right] = looking([-90.0, 0.0]);
    near(left, [-6.0, 0.0]);
    near(right, [-12.0, 0.0]);
    near(looking([0.0, -10.0])[0], [0.0, -3.0]);
    near(looking([0.0, 1.0])[1], [0.0, 5.0]);
}

#[test]
fn the_angle_to_a_place_is_seen_from_the_head() {
    let model = with_eyes(|_| {});
    let rest = Pose::rest(&model);
    let from = |pose: &Pose, target: Vec3| lookat::angles(&model, &rest, pose, target);
    let between = Vec3::new(0.0, 2.05, 0.1);
    near(from(&rest, between + Vec3::Z), [0.0, 0.0]);
    near(from(&rest, between + Vec3::new(1.0, 0.0, 1.0)), [45.0, 0.0]);
    near(
        from(&rest, between + Vec3::new(0.0, -1.0, 1.0)),
        [0.0, 45.0],
    );
    assert_eq!(from(&rest, between), [0.0; 2], "between its own eyes");
    // With the head turned 45 degrees to its left, that place is straight ahead.
    let mut turned = rest.clone();
    turned.turn(&model, 1, Quat::from_rotation_y(45.0_f32.to_radians()));
    near(from(&turned, Vec3::new(100.0, 2.05, 100.0)), [0.0, 0.0]);
}

#[test]
fn faces_move_the_eyes_when_the_file_says_so() {
    let model = with_eyes(|vrm| {
        vrm["lookAt"] = json!({ "type": "expression",
            "rangeMapHorizontalOuter": { "inputMaxValue": 90, "outputScale": 1 } });
    });
    let rest = Pose::rest(&model);
    let mut pose = rest.clone();
    let faces = lookat::apply(&model, &rest, &mut pose, [-45.0, 9.0]);
    assert_eq!(faces, [("lookRight".into(), 0.5), ("lookDown".into(), 0.1)]);
    assert_eq!(pose.local, rest.local, "the bones stay");
}

#[test]
fn limits_are_read_from_both_versions_and_nonsense_is_harmless() {
    let old = figure_with(|root| {
        root["extensions"] = json!({ "VRM": {
            "humanoid": { "humanBones": [
                { "bone": "hips", "node": 0 }, { "bone": "head", "node": 1 }] },
            "firstPerson": {
                "firstPersonBoneOffset": { "x": 0, "y": 0.06, "z": 0.1 },
                "lookAtTypeName": "BlendShape",
                "lookAtHorizontalInner": { "xRange": 90, "yRange": 8 },
                "lookAtVerticalUp": { "xRange": 45, "yRange": 0.5 } } } });
    })
    .expect("loads");
    let look = old.look_at;
    assert!(look.by_face);
    assert_eq!(look.from, Some(Vec3::new(0.0, 0.06, -0.1)));
    let range = |most, turn| Range { most, turn };
    assert_eq!((look.inner, look.up), (range(90.0, 8.0), range(45.0, 0.5)));
    assert_eq!(look.outer, range(90.0, 1.0), "left out");

    assert_eq!(with_eyes(|_| {}).look_at, LookAt::default());
    let odd = with_eyes(|vrm| {
        vrm["lookAt"] = json!({ "type": 7, "offsetFromHeadBone": [1],
            "rangeMapVerticalUp": { "inputMaxValue": -5, "outputScale": "x" } });
    });
    assert_eq!(odd.look_at.from, None);
    assert_eq!(odd.look_at.up, range(0.0, 10.0));
}

#[test]
fn it_blinks_every_two_to_six_seconds_and_opens_its_eyes_again() {
    let model = with_eyes(|vrm| {
        vrm["expressions"]["preset"]["blink"] = json!({});
    });
    for seed in [1, 2, 99] {
        let mut idle = Idle::new(Pose::rest(&model), seed);
        let (mut gaps, mut open, mut shut) = (Vec::new(), 0.0, false);
        for _ in 0..30 * 120 {
            let (_, faces) = idle.step(&model, FRAME, AHEAD);
            let lids = idle.lids();
            let told = faces.iter().find(|(name, _)| name == "blink");
            assert_eq!(told.map_or(0.0, |(_, strength)| *strength), lids);
            if lids > 0.0 && open > 0.0 {
                gaps.push(open);
                open = 0.0;
            }
            if lids == 0.0 {
                open += FRAME;
            }
            shut |= lids > 0.99;
        }
        assert!(shut, "{seed}: never quite shut");
        assert!(gaps.len() >= 18, "{seed}: {} blinks", gaps.len());
        assert!(gaps.iter().all(|gap| (1.9..6.2).contains(gap)), "{gaps:?}");
        let (least, most) = gaps
            .iter()
            .fold((9.0_f32, 0.0_f32), |(a, b), g| (a.min(*g), b.max(*g)));
        assert!(most - least > 1.0, "{seed}: not at random");
    }
}

/// Two minutes of standing there, every step.
fn minutes(model: &Model, seed: u64, talking: bool) -> (Pose, Vec<Pose>) {
    let rest = Pose::relaxed(model);
    let mut idle = Idle::new(rest.clone(), seed);
    idle.talk(talking);
    let poses = (0..30 * 120).map(|_| idle.step(model, FRAME, AHEAD).0);
    (rest, poses.collect())
}

#[test]
fn it_moves_calmly_and_its_feet_stay_where_they_are() {
    let mut models = vec![with_eyes(|_| {})];
    models.extend(real_files().iter().map(|file| crate::load(file).unwrap()));
    each(models, |model| {
        let model = &model;
        let name = &model.info.title;
        let mut idle = Idle::new(Pose::relaxed(model), 5);
        let start = idle.step(model, 0.0, AHEAD).0;
        let (rest, poses) = minutes(model, 5, false);
        let at = |pose: &Pose, bone: &str| model.bones.get(bone).map(|&n| pose.position(n));
        for bone in ["head", "chest", "leftHand", "rightHand", "leftLowerLeg"] {
            let (Some(first), Some(still)) = (at(&start, bone), at(&rest, bone)) else {
                continue;
            };
            assert!(first.distance(still) < 0.03, "{name}: {bone} starts off");
            let mut before = first;
            for pose in &poses {
                let now = at(pose, bone).unwrap();
                assert!(now.distance(before) < 0.02, "{name}: {bone} jumps");
                assert!(now.distance(still) < 0.3, "{name}: {bone} goes too far");
                before = now;
            }
        }
        for foot in ["leftFoot", "rightFoot", "leftToes", "rightToes"] {
            let Some(still) = at(&rest, foot) else {
                continue;
            };
            let slid = poses.iter().map(|p| at(p, foot).unwrap().distance(still));
            let slid = slid.fold(0.0, f32::max);
            assert!(slid < 0.002, "{name}: {foot} slides {slid}");
        }
        if !model.bones.contains_key("leftFoot") {
            return;
        }
        // From one leg to the other, seen in the hips and even more in the head.
        for (bone, least) in [("hips", 0.05), ("head", 0.05)] {
            let sides = poses.iter().map(|pose| at(pose, bone).unwrap().x);
            let (low, high) = sides.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
            assert!(high - low > least, "{name}: {bone} hardly moves");
        }
    });
}

#[test]
fn now_and_then_it_looks_around_and_talking_it_uses_its_hands() {
    each(real_files(), |file| {
        let model = crate::load(&file).unwrap();
        let name = &model.info.title;
        let head = model.bones["head"];
        let ((rest, quiet), (_, talking)) = std::thread::scope(|scope| {
            let talking = scope.spawn(|| minutes(&model, 5, true));
            (minutes(&model, 5, false), talking.join().unwrap())
        });
        let turn = |pose: &Pose| pose.world[head].to_scale_rotation_translation().1;
        let aside = |pose: &Pose| {
            let to = turn(pose) * turn(&rest).inverse() * Vec3::Z;
            to.x.atan2(to.z).to_degrees().abs()
        };
        let most = quiet.iter().map(aside).fold(0.0, f32::max);
        assert!((22.0..60.0).contains(&most), "{name}: {most}");
        // Most of the time it faces the viewer.
        let away = quiet.iter().filter(|pose| aside(pose) > 20.0).count();
        assert!(away < quiet.len() / 4, "{name}: {away}");

        let hands = |poses: &[Pose]| -> f32 {
            let hands = ["leftHand", "rightHand"].map(|hand| model.bones[hand]);
            let pairs = poses.windows(2);
            pairs
                .flat_map(|pair| hands.map(|hand| (&pair[0], &pair[1], hand)))
                .map(|(a, b, hand)| a.position(hand).distance(b.position(hand)))
                .sum()
        };
        assert!(hands(&talking) > 1.5 * hands(&quiet), "{name}");
    });
}

#[test]
fn the_head_follows_the_eyes_a_little() {
    let model = with_eyes(|_| {});
    let head = |target: Vec3| {
        let mut idle = Idle::new(Pose::rest(&model), 5);
        let mut pose = Pose::rest(&model);
        for _ in 0..60 {
            pose = idle.step(&model, FRAME, target).0;
        }
        let to = pose.world[model.bones["head"]].transform_vector3(Vec3::Z);
        to.x.atan2(to.z).to_degrees()
    };
    let far = 100.0;
    let more = head(Vec3::new(far, 2.05, far)) - head(AHEAD);
    assert!((3.0..14.0).contains(&more), "{more}");
    // Not to what is behind it.
    assert!((head(-AHEAD) - head(AHEAD)).abs() < 0.5);
}

#[test]
fn eyes_glance_quickly_and_ignore_what_is_behind() {
    let model = with_eyes(|_| {});
    let mut idle = Idle::new(Pose::rest(&model), 5);
    let mut look = |target: Vec3, frames: usize| {
        let mut pose = Pose::rest(&model);
        for _ in 0..frames {
            pose = idle.step(&model, FRAME, target).0;
        }
        let head = model.bones["head"];
        let turn = |pose: &Pose| pose.world[head].to_scale_rotation_translation().1;
        let head = (turn(&pose) * turn(&Pose::rest(&model)).inverse()) * Vec3::Z;
        eye(&model, &pose, "leftEye")[0] - head.x.atan2(head.z).to_degrees()
    };
    let side = Vec3::new(100.0, 2.05, 0.0);
    let first = look(side, 1);
    assert!(first > 3.0 && first < 15.0, "on its way: {first}");
    assert!(look(side, 15) > 18.0, "there after half a second");
    assert!(look(-AHEAD, 30).abs() < 0.5, "straight ahead again");
}

#[test]
fn real_eyes_follow() {
    for file in real_files() {
        let model = crate::load(&file).unwrap();
        let rest = Pose::relaxed(&model);
        let mut pose = rest.clone();
        let faces = lookat::apply(&model, &rest, &mut pose, [90.0, 0.0]);
        println!("{}: {:?}", model.info.title, model.look_at);
        if model.look_at.by_face {
            let weights = crate::face_weights(&model, &faces);
            assert!(weights.iter().flatten().any(|w| *w > 0.5));
        } else {
            assert!(eye(&model, &pose, "leftEye")[0] > 5.0, "{}", file.display());
        }
        let ahead = rest.position(model.bones["head"]) + Vec3::new(0.0, 0.06, 100.0);
        near(lookat::angles(&model, &rest, &rest, ahead), [0.0, 0.0]);
    }
}
