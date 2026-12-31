//! Poses, faces, motions and looks a character is told, on a small file and on every entry
//! of the real ones.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};

use crate::limbs::Limb;
use crate::look::{Look, MaterialChange, color, color_text};
use crate::model::Model;
use crate::tests::{each, figure_with, glb, real_files};
use crate::{
    Clip, Idle, LISTS, Moves, Pose, READY, Step, catalog, face_weights, load, painted, read_vrma,
    ready,
};

const FRAME: f32 = 1.0 / 30.0;

fn run(idle: &mut Idle, model: &Model, seconds: f32) -> (Pose, Vec<(String, f32)>) {
    let steps = (seconds / FRAME).round().max(1.0) as usize;
    let mut last = None;
    for _ in 0..steps {
        last = Some(idle.step(model, FRAME, Vec3::new(0.0, 2.0, 5.0)));
    }
    last.expect("one step")
}

fn told(model: &Model, motion: Value, hold: bool) -> Clip {
    let motion: Moves = serde_json::from_value(motion).expect("reads");
    let mut clip = motion.clip(model).expect("fits");
    clip.hold = hold;
    clip
}

fn turn(at: &Mat4) -> Quat {
    at.to_scale_rotation_translation().1
}

#[test]
fn a_pose_is_reached_held_and_let_go() {
    let model = figure_with(|_| {}).expect("loads");
    let mut idle = Idle::new(Pose::rest(&model), 1);
    let pose = json!({ "steps": [{ "seconds": 0.5, "place": [1, 0, 0],
        "bones": { "leftUpperArm": [0, 0, -90] }, "faces": { "happy": 0.8 } }] });
    let clip = told(&model, pose, true);
    idle.drive.play(&model, clip);
    let elbow = |pose: &Pose| pose.position(3) - pose.position(2);
    let half = elbow(&run(&mut idle, &model, 0.2).0).normalize();
    assert!(half.x > 0.3 && half.y < -0.1, "on its way: {half}");
    let (pose, faces) = run(&mut idle, &model, 5.0);
    let down = elbow(&pose).normalize();
    assert!(down.y < -0.95, "hangs down: {down}");
    assert!((pose.position(0).x - 1.0).abs() < 0.1, "stands beside");
    assert!(faces.contains(&("happy".into(), 0.8)), "{faces:?}");
    assert!(idle.drive.release_one(&model, "LEFTUPPERARM"));
    assert!(!idle.drive.release_one(&model, "head"));
    assert!(elbow(&run(&mut idle, &model, 1.0).0).normalize().x > 0.9);
    idle.drive.release();
    let (pose, faces) = run(&mut idle, &model, 1.0);
    assert!(!idle.drive.acts());
    assert!(pose.position(0).x.abs() < 0.1);
    assert!(faces.iter().all(|(name, _)| name != "happy"));
}

#[test]
fn a_motion_plays_ends_and_repeats() {
    let model = figure_with(|_| {}).expect("loads");
    let mut idle = Idle::new(Pose::rest(&model), 1);
    let steps = json!([
        { "seconds": 0.2, "bones": { "head": [30, 0, 0] } },
        { "seconds": 0.2, "turn": 360 },
    ]);
    let clip = told(&model, json!({ "steps": steps }), false);
    idle.drive.play(&model, clip);
    run(&mut idle, &model, 0.3);
    assert!(idle.drive.plays());
    run(&mut idle, &model, 0.2);
    assert!(!idle.drive.plays() && idle.drive.acts());
    // Letting go does not turn it all the way back.
    let (pose, _) = run(&mut idle, &model, 0.3);
    assert!(turn(&pose.world[0]).angle_between(Quat::IDENTITY) < 0.2);
    run(&mut idle, &model, 0.5);
    assert!(!idle.drive.acts());
    let clip = told(&model, json!({ "steps": steps, "repeat": true }), false);
    idle.drive.play(&model, clip);
    run(&mut idle, &model, 5.0);
    assert!(idle.drive.plays());
    idle.drive.stop(&model);
    run(&mut idle, &model, 1.0);
    assert!(!idle.drive.acts());
}

#[test]
fn a_wrong_order_says_what_there_is() {
    let model = figure_with(|_| {}).expect("loads");
    let refused = |step: Value| {
        let step: Step = serde_json::from_value(step).expect("reads");
        let motion = Moves {
            steps: vec![step],
            repeat: false,
            hammer: false,
        };
        motion.clip(&model).expect_err("refused").to_string()
    };
    let says = refused(json!({ "bones": { "leftArm": [0, 0, 0] } }));
    assert!(says.contains("leftUpperArm"), "{says}");
    let says = refused(json!({ "faces": { "smile": 1 } }));
    assert!(says.contains("happy"), "{says}");
    assert!(refused(json!({ "faces": { "happy": 80 } })).contains("0 to 1"));
    assert!(refused(json!({ "place": [900, 0, 0] })).contains("metres"));
    assert!(refused(json!({ "seconds": -1 })).contains("seconds"));
}

#[test]
fn the_look_changes_and_goes_back() {
    let model = figure_with(|_| {}).expect("loads");
    let mut look = Look::default();
    look.show(&model, &["body".into()], false).expect("hides");
    assert!(look.is_hidden(0));
    look.show(&model, &["all".into()], true).expect("shows");
    assert!(!look.is_hidden(0));
    let wrong = look.show(&model, &["hat".into()], false);
    assert!(wrong.expect_err("refused").to_string().contains("body"));
    let mut by = MaterialChange {
        color: Some("#ff0080".into()),
        opacity: Some(0.5),
        ..MaterialChange::default()
    };
    look.change(&model, "material 0", &by).expect("changes");
    let now = painted(&model, &look, &[]);
    assert_eq!(color_text(&now[0].1.color), "#ff0080");
    assert_eq!(now[0].1.color[3], 0.5);
    by.color = Some("red".into());
    assert!(look.change(&model, "material 0", &by).is_err());
    let reset = MaterialChange {
        reset: true,
        ..MaterialChange::default()
    };
    look.change(&model, "material 0", &reset).expect("resets");
    assert!(painted(&model, &look, &[]).is_empty());
    assert_eq!(color_text(&color("#123456").expect("reads")), "#123456");
}

/// A recording in which the arm goes down and the hips go up, on a figure whose arm bone
/// lies differently from ours.
fn recording() -> Vec<u8> {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let numbers = [
        0.0, 1.0, // times, 0..8
        0.0, 0.0, half, half, // the arm at rest, 8..24
        0.0, 0.0, 0.0, 1.0, // and hanging, 24..40
        0.0, 2.0, 0.0, 0.0, 2.2, 0.0_f32, // the hips, 40..64
    ];
    let bin: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    let root = json!({
        "asset": { "version": "2.0" },
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" },
            { "bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3" },
        ],
        "bufferViews": [
            { "buffer": 0, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 8, "byteLength": 32 },
            { "buffer": 0, "byteOffset": 40, "byteLength": 24 },
        ],
        "nodes": [
            { "name": "h", "translation": [0, 2, 0], "children": [1] },
            { "name": "a", "translation": [0.2, 1, 0], "rotation": [0, 0, half, half] },
        ],
        "animations": [{
            "channels": [
                { "sampler": 0, "target": { "node": 1, "path": "rotation" } },
                { "sampler": 1, "target": { "node": 0, "path": "translation" } },
            ],
            "samplers": [{ "input": 0, "output": 1 }, { "input": 0, "output": 2 }],
        }],
        "extensions": { "VRMC_vrm_animation": { "specVersion": "1.0", "humanoid": {
            "humanBones": { "hips": { "node": 0 }, "leftUpperArm": { "node": 1 } } } } },
    });
    glb(&root, &bin)
}

#[test]
fn a_recorded_motion_fits_another_body() {
    let model = figure_with(|_| {}).expect("loads");
    let mut clip = read_vrma(&recording(), &model).expect("reads");
    clip.hold = true;
    let mut idle = Idle::new(Pose::rest(&model), 1);
    idle.drive.play(&model, clip);
    let (pose, _) = run(&mut idle, &model, 3.0);
    let arm = (pose.position(3) - pose.position(2)).normalize();
    assert!(arm.y < -0.95, "hangs down: {arm}");
    // Half the size, so half the way.
    assert!(
        (pose.position(0).y - 1.1).abs() < 0.03,
        "{}",
        pose.position(0)
    );
    let own = figure_with(|_| {}).map(|_| crate::tests::figure());
    let (root, bin) = own.expect("a character");
    assert!(read_vrma(&glb(&root, &bin), &model).is_err());
}

/// Uses every entry of the lists on every real character; each must do something.
#[test]
fn every_entry_of_every_real_character_can_be_driven() {
    let mut files = real_files();
    files.extend(std::env::var_os("SLIMLLM_TEST_RIBS").map(Into::into));
    let report = std::sync::Mutex::new(Vec::new());
    each(files, |file| {
        let model = load(&file).expect("loads");
        let mut wrong = Vec::new();
        let list = |what: &str| catalog(&model, &Look::default(), what).expect("a list");
        for what in LISTS {
            assert!(list(what).is_object());
        }
        let idle = Idle::new(Pose::relaxed(&model), 1);
        let plain = run(&mut idle.clone(), &model, FRAME).0;
        let bones = list("bones")["bones"].as_array().expect("bones").clone();
        // The big part of the work: 362 bones for one character. Every one is tried.
        let still = |bone: &serde_json::Value| {
            let name = bone["name"].as_str().expect("a name");
            let at = crate::order::bone(&model, name).expect("a bone");
            // One pose may be the one it is in already.
            let moved = [[40.0, 0.0, 0.0], [0.0, 40.0, 0.0]].iter().any(|to| {
                let mut idle = idle.clone();
                let step = json!([{ "seconds": 0, "bones": { name: to } }]);
                let clip = told(&model, json!({ "steps": step }), true);
                idle.drive.play(&model, clip);
                let pose = run(&mut idle, &model, FRAME).0;
                turn(&pose.world[at]).angle_between(turn(&plain.world[at])) > 0.1
            });
            (!moved).then(|| format!("bone {name}"))
        };
        let part = bones.len().div_ceil(4).max(1);
        std::thread::scope(|scope| {
            let work = |part| {
                let still = &still;
                let part: &[serde_json::Value] = part;
                scope.spawn(move || part.iter().filter_map(still).collect::<Vec<_>>())
            };
            let work: Vec<_> = bones.chunks(part).map(work).collect();
            for part in work {
                wrong.extend(part.join().expect("no panic"));
            }
        });
        let faces = list("faces")["faces"].as_array().expect("faces").clone();
        let mut empty = Vec::new();
        for face in &faces {
            let name = face.as_str().expect("a name");
            let known = model.face(name).expect("a face");
            if known.morphs.is_empty() && known.paints.is_empty() {
                empty.push(name.to_owned());
                continue;
            }
            let on = [(name.to_owned(), 1.0)];
            let weights = face_weights(&model, &on);
            let moves = weights.iter().flatten().any(|weight| *weight != 0.0);
            if !moves && painted(&model, &Look::default(), &on).is_empty() {
                wrong.push(format!("face {name}"));
            }
        }
        let parts = list("parts")["parts"].as_array().expect("parts").clone();
        for (at, part) in parts.iter().enumerate() {
            let mut look = Look::default();
            let name = part["name"].as_str().expect("a name").to_owned();
            look.show(&model, std::slice::from_ref(&name), false)
                .expect("hides");
            if !look.is_hidden(at) {
                wrong.push(format!("part {name}"));
            }
        }
        let materials = list("materials")["materials"]
            .as_array()
            .expect("m")
            .clone();
        for (at, material) in materials.iter().enumerate() {
            let name = material["name"].as_str().expect("a name");
            let mut look = Look::default();
            let by = MaterialChange {
                color: Some("#13579b".into()),
                ..MaterialChange::default()
            };
            look.change(&model, name, &by).expect("changes");
            if look.changed().next().map(|(m, _)| m) != Some(at) {
                wrong.push(format!("material {name}"));
            }
        }
        for name in READY {
            if Limb::moved_by(name).is_some_and(|limb| !limb.shows(&model, &BTreeSet::new())) {
                assert!(ready(&model, name).is_err(), "{name} without the limb");
                continue;
            }
            let mut idle = idle.clone();
            let clip = ready(&model, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            idle.drive.play(&model, clip);
            let pose = run(&mut idle, &model, 0.4).0;
            let far =
                |node: &usize| turn(&pose.world[*node]).angle_between(turn(&plain.world[*node]));
            let far = model.bones.values().map(far).fold(0.0, f32::max);
            if far < 0.1 {
                wrong.push(format!("motion {name}"));
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:?}", file.display());
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        report.lock().expect("the report").push(format!(
            "| {name} | {} | {} | {} | {} | {} | {} |",
            bones.len(),
            faces.len() - empty.len(),
            parts.len(),
            materials.len(),
            READY.len(),
            if empty.is_empty() {
                "none".into()
            } else {
                empty.join(", ")
            },
        ));
    });
    let Some(path) = std::env::var_os("SLIMLLM_AVATAR_COVERAGE") else {
        return;
    };
    let mut rows = report.into_inner().expect("the report");
    rows.sort();
    let mut text = String::from(
        "# What the model can move\n\nWritten by the test \
         `every_entry_of_every_real_character_can_be_driven` (`crates/slimllm-avatar`), which \
         uses every entry of `avatar_list` once and checks that something changed. Set \
         `SLIMLLM_AVATAR_COVERAGE` to this file's path to write it again.\n\n\
         | Character | Bones | Faces and shapes | Parts | Materials | Motions | Empty in the \
         file itself |\n|---|---|---|---|---|---|---|\n",
    );
    for row in rows {
        let _ = writeln!(text, "{row}");
    }
    std::fs::write(path, text).expect("written");
}
