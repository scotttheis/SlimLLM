use std::time::{Duration, Instant};

use eframe::egui::{Rect, pos2, vec2};
use slimllm_avatar::glam::Vec3;
use slimllm_avatar::speech::Cue;
use slimllm_avatar::{Expression, Model, Mood, Override, Pose};

use super::{Alive, Mouse, STEP};

#[test]
fn it_keeps_its_pace_however_often_the_window_is_drawn() {
    let model = Model::default();
    let mut alive = Alive::new(&model, Pose::rest(&model), None);
    let start = Instant::now();
    let mut pictures = 0;
    let mut last = alive.pose.clone();
    // Two seconds of a window drawn 240 times a second.
    for frame in 0..480 {
        let now = start + Duration::from_micros(4167) * frame;
        let wait = alive.step(&model, now, Vec3::Z, &[]);
        assert!(wait <= STEP && !wait.is_zero());
        if !std::sync::Arc::ptr_eq(&last, &alive.pose) {
            pictures += 1;
            last = alive.pose.clone();
        }
    }
    assert!((55..=70).contains(&pictures), "{pictures}");
    assert!((alive.clock() - 2.0).abs() < 0.1, "{}", alive.clock());
    // Hidden for an hour: it goes on where it was.
    alive.step(&model, start + Duration::from_secs(3600), Vec3::Z, &[]);
    assert!(alive.clock() < 2.2);
}

#[test]
fn paused_it_does_not_change_and_its_eyes_are_open() {
    let model = Model::default();
    let mut alive = Alive::new(&model, Pose::rest(&model), None);
    let mut now = Instant::now();
    while alive.idle.lids() == 0.0 {
        now += STEP;
        alive.step(&model, now, Vec3::Z, &[]);
        assert!(alive.clock() < 10.0, "no blink");
    }
    alive.hold(&model, Vec3::Z);
    assert_eq!(alive.idle.lids(), 0.0);
    let (pose, clock) = (alive.pose.clone(), alive.clock());
    alive.hold(&model, Vec3::X);
    assert!(std::sync::Arc::ptr_eq(&pose, &alive.pose));
    assert_eq!(alive.clock(), clock);
}

#[test]
fn the_mouse_is_followed_until_it_rests() {
    let stage = Rect::from_min_size(pos2(100.0, 0.0), vec2(200.0, 100.0));
    let mut mouse = Mouse::default();
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    assert_eq!(mouse.follow(None, stage, start), None);
    let corner = Some(pos2(300.0, 0.0));
    assert_eq!(mouse.follow(corner, stage, at(0)), Some([1.0, 1.0]));
    assert_eq!(mouse.follow(corner, stage, at(4)), Some([1.0, 1.0]));
    assert_eq!(mouse.follow(corner, stage, at(6)), None);
    let beside = Some(pos2(0.0, 100.0));
    assert_eq!(mouse.follow(beside, stage, at(7)), Some([-2.0, -1.0]));
}

fn vowels() -> Model {
    let face = |name: &str| Expression {
        name: name.into(),
        standard: true,
        binary: false,
        ..Expression::default()
    };
    let mut model = Model::default();
    model.expressions = ["aa", "ih", "ou", "ee", "oh"].map(face).into();
    model
}

#[test]
fn the_mouth_moves_with_the_words_and_closes_after_them() {
    let model = vowels();
    let mut alive = Alive::new(&model, Pose::rest(&model), None);
    let mut now = Instant::now();
    let word = Cue::held("AA").unwrap();
    alive.step(&model, now, Vec3::Z, &[word]);
    assert!(
        alive.talking
            && alive
                .faces
                .iter()
                .any(|(name, how)| name == "aa" && *how > 0.4)
    );
    now += STEP;
    alive.step(&model, now, Vec3::Z, &[]);
    assert!(!alive.talking && !alive.faces.iter().any(|(name, _)| name == "aa"));
    // Paused in the middle of a word it does not stay with its mouth open.
    now += STEP;
    alive.step(&model, now, Vec3::Z, &[word]);
    alive.hold(&model, Vec3::Z);
    assert!(!alive.talking && !alive.faces.iter().any(|(name, _)| name == "aa"));
}

#[test]
fn a_sound_can_be_held_for_a_picture() {
    let model = vowels();
    let held = |face: &str| {
        let alive = Alive::new(&model, Pose::rest(&model), Some(face.into()));
        alive
            .faces
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    assert!(held("sound:UW").contains(&"ou".to_owned()));
    assert!(held("sound:M").iter().all(|name| name != "aa"));
    assert_eq!(held("happy"), ["happy"]);
}

fn moody(mouth: Override) -> Model {
    let mut model = vowels();
    model.expressions.push(Expression {
        name: "sad".into(),
        mouth,
        ..Expression::default()
    });
    model
}

fn strength(alive: &Alive, name: &str) -> f32 {
    let found = alive.faces.iter().find(|(face, _)| face == name);
    found.map_or(0.0, |(_, strength)| *strength)
}

#[test]
fn a_mood_leaves_the_talking_mouth_as_it_is() {
    let word = [Cue::held("AA").unwrap()];
    let mouth = |mood, rule| {
        let model = moody(rule);
        let mut alive = Alive::new(&model, Pose::rest(&model), None);
        let mut now = Instant::now();
        for frame in 0..60 {
            alive.set_mood(mood);
            let lips: &[Cue] = if frame < 40 { &[] } else { &word };
            alive.step(&model, now, Vec3::Z, lips);
            now += STEP;
        }
        strength(&alive, "aa")
    };
    let plain = mouth(Mood::Neutral, Override::None);
    assert!(plain > 0.4);
    for rule in [Override::None, Override::Block, Override::Blend(1.0)] {
        assert_eq!(mouth(Mood::Error, rule), plain, "{rule:?}");
    }
}

#[test]
fn paused_a_mood_leaves_the_face_and_nothing_changes_after_that() {
    let model = moody(Override::None);
    let mut alive = Alive::new(&model, Pose::rest(&model), None);
    let mut now = Instant::now();
    for _ in 0..30 {
        alive.set_mood(Mood::Error);
        alive.step(&model, now, Vec3::Z, &[]);
        now += STEP;
    }
    assert!(strength(&alive, "sad") > 0.6);
    alive.hold(&model, Vec3::Z);
    assert_eq!(strength(&alive, "sad"), 0.0);
    let (pose, weights) = (alive.pose.clone(), alive.weights.clone());
    alive.set_mood(Mood::Thinking);
    alive.hold(&model, Vec3::Z);
    assert!(std::sync::Arc::ptr_eq(&pose, &alive.pose));
    assert!(std::sync::Arc::ptr_eq(&weights, &alive.weights));
}

#[test]
fn a_held_face_wins_over_a_mood() {
    let model = moody(Override::Block);
    let mut alive = Alive::new(&model, Pose::rest(&model), Some("happy".into()));
    let mut now = Instant::now();
    for _ in 0..30 {
        alive.set_mood(Mood::Error);
        alive.step(&model, now, Vec3::Z, &[]);
        now += STEP;
    }
    assert_eq!(strength(&alive, "sad"), 0.0);
    assert_eq!(strength(&alive, "happy"), 1.0);
}
