use super::*;
use crate::model::Expression;

/// Sounds one after the other, each this long, starting at `from`.
fn say(sounds: &[&str], each: f32, from: f32) -> Vec<Cue> {
    let cues = sounds.iter().enumerate().map(|(i, sound)| {
        let start = from + each * i as f32;
        Cue {
            start,
            end: start + each,
            ..Cue::held(sound).expect("a sound")
        }
    });
    cues.collect()
}

/// The mouth `at` seconds into what is said, as it is seen.
fn at(sounds: &[&str], at: f32) -> Mouth {
    Mouth::now(&say(sounds, 0.1, LEAD - at))
}

#[test]
fn a_silent_mouth_rests() {
    assert_eq!(Mouth::now(&[]), Mouth::default());
    assert_eq!(at(&["AA"], -1.0), Mouth::default());
    assert_eq!(at(&["AA"], 1.0), Mouth::default());
}

#[test]
fn lips_always_meet_for_m_b_and_p() {
    for sound in ["M", "B", "P"] {
        for next in KNOWN {
            let closed = at(&["AA", sound, next], 0.15);
            assert!(closed.press > 0.99, "{sound} {next}: {closed:?}");
            assert!(closed.jaw < 0.2, "{sound} {next}: {closed:?}");
        }
    }
    // Even when it is said so fast that a picture could miss it.
    let quick = say(&["M"], 0.02, LEAD - 0.01);
    for by in [-0.017, 0.017] {
        let moved = Cue {
            start: quick[0].start + by,
            end: quick[0].end + by,
            ..quick[0]
        };
        assert!(Mouth::now(&[moved]).press > 0.95);
    }
}

#[test]
fn the_lower_lip_is_tucked_for_f_and_v() {
    for sound in ["F", "V"] {
        let mouth = at(&["AA", sound, "AA"], 0.15);
        assert!(mouth.tuck > 0.99 && mouth.jaw < 0.3, "{mouth:?}");
    }
}

#[test]
fn round_lips_start_early_and_last_through_the_tongue_sounds() {
    // "Stew": the lips are round before the vowel begins.
    let early = at(&["S", "T", "UW"], 0.15);
    let without = at(&["S", "T", "IY"], 0.15);
    assert!(early.round > 0.3 && without.round < 0.01, "{early:?}");
    let middle = at(&["UW", "N", "UW"], 0.15);
    assert!(middle.round > 0.6, "{middle:?}");
}

#[test]
fn vowels_open_and_hisses_nearly_close() {
    assert!(at(&["AA", "AA"], 0.1).jaw > 0.8);
    assert!(at(&["AA", "S", "AA"], 0.15).jaw < 0.6);
    let see = at(&["S", "IY", "IY"], 0.2);
    assert!(see.wide > 0.6 && see.jaw < 0.35, "{see:?}");
    // The second half of "ow" is rounder than the first.
    let slow = |at: f32| Mouth::now(&say(&["OW"], 0.25, LEAD - at)).round;
    assert!(slow(0.22) > slow(0.03) + 0.2);
    let quiet = Cue {
        loud: 0.1,
        ..Cue::held("AA").expect("a sound")
    };
    let loud = Cue { loud: 1.0, ..quiet };
    assert!(Mouth::now(&[loud]).jaw > 1.5 * Mouth::now(&[quiet]).jaw);
}

#[test]
fn it_never_jumps_and_never_leaves_its_limits() {
    let all = |m: &Mouth| [m.jaw, m.round, m.funnel, m.wide, m.teeth, m.press, m.tuck];
    let mut before = Mouth::default();
    // Every sound after another, at a fast talker's pace, looked at 200 times a second.
    for step in -100..900 {
        let now = Mouth::now(&say(&KNOWN, 0.08, -step as f32 / 200.0));
        for (now, before) in all(&now).into_iter().zip(all(&before)) {
            assert!((0.0..=1.0).contains(&now), "{step}: {now}");
            assert!((now - before).abs() < 0.17, "{step}: {before} to {now}");
        }
        before = now;
    }
    assert_eq!(before, Mouth::default());
}

fn with(faces: &[&str]) -> Model {
    let face = |name: &&str| Expression {
        name: (*name).into(),
        standard: false,
        binary: false,
        ..Expression::default()
    };
    Model {
        expressions: faces.iter().map(face).collect(),
        ..Model::default()
    }
}

#[test]
fn detailed_faces_are_used_when_the_file_has_them() {
    let detailed = with(&["JawOpen", "MouthClose", "MouthFunnel", "MouthPucker", "aa"]);
    let vowels = with(&["aa", "ih", "ou", "ee", "oh"]);
    for sound in KNOWN {
        let mouth = Mouth::now(&[Cue::held(sound).expect("a sound")]);
        let names = |model: &Model| -> Vec<String> {
            let faces = mouth.faces(model);
            assert!(faces.iter().all(|(_, how)| (0.0..=1.0).contains(how)));
            faces.into_iter().map(|(name, _)| name).collect()
        };
        assert!(!names(&detailed).contains(&"aa".to_owned()), "{sound}");
        assert!(names(&vowels).iter().all(|name| name.len() == 2), "{sound}");
        let sum: f32 = mouth.faces(&vowels).iter().map(|(_, how)| how).sum();
        assert!(sum <= 1.2, "{sound}: {sum}");
    }
    assert_eq!(Cue::held("nonsense"), None);
}
