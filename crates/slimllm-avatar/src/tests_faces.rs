//! Moods, and how they share the face with the blink, the mouth and the gaze.

use glam::Vec3;
use serde_json::json;

use crate::faces::{self, Room};
use crate::model::{Expression, Model, Morph, Override, Part};
use crate::pose::Pose;
use crate::tests::{each, figure_with, real_files};
use crate::{Idle, Mood};

const FRAME: f32 = 1.0 / 30.0;

fn face(name: &str, blink: Override, mouth: Override) -> Expression {
    Expression {
        name: name.into(),
        standard: true,
        blink,
        mouth,
        ..Expression::default()
    }
}

fn model(faces: Vec<Expression>) -> Model {
    Model {
        expressions: faces,
        ..Model::default()
    }
}

/// All moods and a blink, with the same rule for the blink and the mouth.
fn moody(rule: Override) -> Model {
    let plain = Override::None;
    let moods = ["happy", "relaxed", "sad"].map(|name| face(name, rule, rule));
    let mut faces = Vec::from(moods);
    faces.push(face("blink", plain, plain));
    model(faces)
}

fn strength(faces: &[(String, f32)], name: &str) -> f32 {
    let found = faces.iter().find(|(face, _)| face == name);
    found.map_or(0.0, |(_, strength)| *strength)
}

/// How strong `name` is in each picture of so many seconds.
fn watch(idle: &mut Idle, model: &Model, name: &str, seconds: f32) -> Vec<f32> {
    (0..(seconds / FRAME) as usize)
        .map(|_| strength(&idle.step(model, FRAME, Vec3::Z * 9.0).1, name))
        .collect()
}

fn highest(all: &[f32]) -> f32 {
    all.iter().copied().fold(0.0, f32::max)
}

#[test]
fn a_short_mood_comes_gently_and_goes_by_itself() {
    let model = moody(Override::None);
    for (mood, name, gone) in [(Mood::Finished, "happy", 3.5), (Mood::Error, "sad", 7.5)] {
        let mut idle = Idle::new(Pose::rest(&model), 1);
        idle.set_mood(mood);
        let seen = watch(&mut idle, &model, name, gone);
        assert!((0.6..=0.8).contains(&highest(&seen)), "{name}");
        assert_eq!(seen.last(), Some(&0.0), "{name}");
        assert!(seen[0] < 0.1);
        for pair in seen.windows(2) {
            assert!((pair[1] - pair[0]).abs() < 0.12, "{name}: {pair:?}");
        }
        assert!(!idle.moody());
        // The app goes on saying the same.
        idle.set_mood(mood);
        assert_eq!(highest(&watch(&mut idle, &model, name, 1.0)), 0.0);
        idle.set_mood(Mood::Neutral);
        idle.set_mood(mood);
        assert!(highest(&watch(&mut idle, &model, name, 1.0)) > 0.6);
    }
}

#[test]
fn a_file_without_the_face_shows_nothing() {
    let model = model(Vec::new());
    let mut idle = Idle::new(Pose::rest(&model), 1);
    for mood in [Mood::Thinking, Mood::Answering, Mood::Finished, Mood::Error] {
        idle.set_mood(mood);
        for _ in 0..30 {
            let (_, faces) = idle.step(&model, FRAME, Vec3::Z);
            assert!(faces.iter().all(|(name, _)| name.starts_with("blink")));
        }
    }
}

#[test]
fn answering_stays_and_still_blinks() {
    let model = moody(Override::Blend(0.4));
    let mut idle = Idle::new(Pose::rest(&model), 1);
    idle.set_mood(Mood::Answering);
    watch(&mut idle, &model, "relaxed", 1.0);
    let seen = watch(&mut idle, &model, "relaxed", 20.0);
    assert!(seen.iter().all(|now| (*now - 0.3).abs() < 0.01));
    assert!(highest(&watch(&mut idle, &model, "blink", 20.0)) > 0.8);
}

#[test]
fn eyes_are_never_shut_twice_and_a_blink_never_jumps() {
    for rule in [Override::Block, Override::Blend(1.0)] {
        let model = moody(rule);
        for seed in 0..40 {
            let mut idle = Idle::new(Pose::rest(&model), seed);
            watch(&mut idle, &model, "blink", 2.0 + seed as f32 * 0.1);
            idle.set_mood(Mood::Finished);
            let mut before = idle.lids();
            for _ in 0..150 {
                let (_, faces) = idle.step(&model, FRAME, Vec3::Z);
                let (happy, blink) = (strength(&faces, "happy"), strength(&faces, "blink"));
                assert!(happy + blink <= 1.001, "{rule:?} {seed}: {happy} {blink}");
                if rule == Override::Block {
                    assert!(happy == 0.0 || blink == 0.0, "{seed}");
                }
                // An ordinary blink shuts in two pictures.
                assert!((blink - before).abs() < 0.6, "{seed}: {before} to {blink}");
                before = blink;
            }
        }
    }
}

#[test]
fn a_mood_makes_way_for_talking_and_returns_after_it() {
    let seen = |rule: Override| {
        let model = moody(rule);
        let mut idle = Idle::new(Pose::rest(&model), 1);
        idle.set_mood(Mood::Error);
        watch(&mut idle, &model, "sad", 1.0);
        idle.talk(true);
        let talking = watch(&mut idle, &model, "sad", 0.5);
        idle.talk(false);
        let pause = watch(&mut idle, &model, "sad", 0.5);
        [
            talking[talking.len() - 1],
            highest(&pause),
            highest(&watch(&mut idle, &model, "sad", 1.5)),
        ]
    };
    for rule in [Override::Block, Override::Blend(1.0)] {
        let [talking, pause, after] = seen(rule);
        assert_eq!([talking, pause], [0.0, 0.0], "{rule:?}");
        assert!(after > 0.6, "{rule:?}: {after}");
    }
    assert!(seen(Override::Blend(0.5))[0] > 0.3);
    assert!(seen(Override::None)[0] > 0.6);
}

#[test]
fn thinking_looks_up_and_back() {
    let mut model = moody(Override::None);
    model.look_at.by_face = true;
    model.look_at.up.turn = 1.0;
    model.look_at.outer.turn = 1.0;
    model.bones.insert("head".into(), 0);
    model.nodes.push(Default::default());
    model.order.push(0);
    let mut idle = Idle::new(Pose::rest(&model), 1);
    let before = highest(&watch(&mut idle, &model, "lookUp", 1.0));
    idle.set_mood(Mood::Thinking);
    watch(&mut idle, &model, "lookUp", 1.0);
    let seen = watch(&mut idle, &model, "lookUp", 1.0);
    assert!(before < 0.5 && seen.iter().all(|up| *up > 0.7), "{before}");
    // Paused it looks at the viewer again, and thinks on after it.
    idle.plain_face();
    assert!(!idle.moody());
    assert!(strength(&idle.step(&model, 0.0, Vec3::Z).1, "lookUp") < 0.5);
    watch(&mut idle, &model, "lookUp", 1.0);
    assert!(idle.moody());
    idle.set_mood(Mood::Neutral);
    assert!(watch(&mut idle, &model, "lookUp", 1.0).pop() < Some(0.5));
}

#[test]
fn eyes_without_bones_look_up_with_their_face() {
    let model = model(vec![face("lookUp", Override::None, Override::None)]);
    let mut idle = Idle::new(Pose::rest(&model), 1);
    idle.set_mood(Mood::Thinking);
    assert!(highest(&watch(&mut idle, &model, "lookUp", 1.0)) > 0.7);
}

#[test]
fn the_files_rules_are_read_and_obeyed() {
    let model = figure_with(|root| {
        root["extensions"]["VRMC_vrm"]["expressions"]["preset"] = json!({
            "happy": { "overrideBlink": "block", "overrideMouth": "blend", "overrideLookAt": "none" },
            "sad": { "isBinary": true, "overrideMouth": "blend", "overrideLookAt": "block" },
            "blink": { "overrideMouth": "block" },
        });
    })
    .expect("loads");
    let room = |name: &str, strength: f32| faces::room(&model, &[(name.into(), strength)]);
    let all = |blink, mouth, look| Room { blink, mouth, look };
    assert_eq!(room("happy", 0.25), all(0.0, 0.75, 1.0));
    assert_eq!(room("happy", 0.0), all(1.0, 1.0, 1.0));
    assert_eq!(room("sad", 0.4), all(1.0, 1.0, 1.0));
    assert_eq!(room("sad", 0.6), all(1.0, 0.0, 0.0));
    assert_eq!(room("blink", 1.0), all(1.0, 1.0, 1.0));
    assert_eq!(room("nothing", 1.0), all(1.0, 1.0, 1.0));
}

#[test]
fn what_a_file_does_not_say_its_shapes_tell() {
    let morph = |moves: &[(u32, Vec3)]| Morph {
        moves: moves
            .iter()
            .map(|(at, by)| (*at, *by, Vec3::ZERO))
            .collect(),
    };
    let named = |name: &str, shape: usize| Expression {
        morphs: vec![(0, shape, 1.0)],
        ..face(name, Override::Unsaid, Override::Unsaid)
    };
    let mut model = model(vec![
        named("blink", 0),
        named("aa", 1),
        named("happy", 2),
        named("sad", 3),
        Expression {
            blink: Override::None,
            ..named("relaxed", 2)
        },
    ]);
    model.parts.push(Part {
        morphs: vec![
            morph(&[(0, Vec3::NEG_Y)]),
            morph(&[(1, Vec3::NEG_Y)]),
            // Shuts the eyes halfway and lifts the chin.
            morph(&[(0, Vec3::NEG_Y * 0.5), (1, Vec3::Y)]),
            // Drops the jaw further than talking does; its brows are its own.
            morph(&[(1, Vec3::NEG_Y * 2.0), (2, Vec3::Y)]),
        ],
        ..Part::default()
    });
    faces::guess(&mut model);
    let rules = |name: &str| {
        let face = model.expression(name).expect("a face");
        (face.blink, face.mouth)
    };
    assert_eq!(rules("happy"), (Override::Blend(0.5), Override::None));
    assert_eq!(rules("sad"), (Override::None, Override::Blend(1.0)));
    assert_eq!(rules("relaxed").0, Override::None, "the file's word counts");
    assert_eq!(rules("blink"), (Override::Unsaid, Override::Unsaid));
}

#[test]
fn moods_of_real_characters() {
    each(real_files(), |file| {
        let mut model = crate::load(&file).expect("loads");
        let name = file.file_name().unwrap_or_default().to_owned();
        for face in ["happy", "relaxed", "sad"] {
            let Some(face) = model.expression(face) else {
                continue;
            };
            println!("{name:?} {} {:?} {:?}", face.name, face.blink, face.mouth);
            assert_ne!(face.blink, Override::Unsaid);
            assert_ne!(face.mouth, Override::Unsaid);
        }
        for face in &mut model.expressions {
            (face.blink, face.mouth) = Default::default();
        }
        faces::guess(&mut model);
        for face in ["happy", "relaxed", "sad"] {
            if let Some(face) = model.expression(face) {
                println!(
                    "{name:?} {} by shape {:?} {:?}",
                    face.name, face.blink, face.mouth
                );
            }
        }
    });
}
