//! Gestures: each does what it is called, smoothly, and ends by itself.

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::pose::Pose;
use crate::stance;
use crate::tests::{each, figure_with, real_files};
use crate::{Gesture, Idle, Style, Travel};

const BOTH: [Style; 2] = [Style::Male, Style::Female];

const FRAME: f32 = 1.0 / 30.0;
const VIEWER: Vec3 = Vec3::new(0.0, 1.4, 4.0);

fn at(model: &Model, pose: &Pose, bone: &str) -> Vec3 {
    pose.position(model.bones[bone])
}

/// How far a bone has turned since `rest`.
fn turned(model: &Model, rest: &Pose, pose: &Pose, bone: &str) -> Quat {
    let turn = |pose: &Pose| {
        pose.world[model.bones[bone]]
            .to_scale_rotation_translation()
            .1
    };
    turn(pose) * turn(rest).inverse()
}

/// Every step of a second at ease, then this and six seconds more.
fn film(model: &Model, talking: bool, plays: &[(usize, Gesture, Style)], moved: Vec3) -> Vec<Pose> {
    let mut idle = Idle::new(Pose::relaxed(model), 5);
    idle.talk(talking);
    let last = plays.last().map_or(0, |(at, ..)| *at);
    (0..last + 210)
        .map(|frame| {
            for (_, gesture, style) in plays.iter().filter(|(at, ..)| *at == frame) {
                idle.play(*gesture, *style);
            }
            if (45..60).contains(&frame) {
                idle.push(Travel {
                    along: moved * FRAME,
                    turn: 0.0,
                });
            }
            idle.step(model, FRAME, VIEWER).0
        })
        .collect()
}

fn models() -> Vec<Model> {
    let files = real_files();
    files
        .iter()
        .map(|file| crate::load(file).unwrap())
        .collect()
}

#[test]
fn every_gesture_has_its_name() {
    for gesture in Gesture::ALL {
        assert_eq!(Gesture::from_name(gesture.name()), Some(gesture));
    }
    assert_eq!(Gesture::from_name("Wave "), None);
}

#[test]
fn a_gesture_ends_by_itself_and_a_new_one_takes_over() {
    // A figure without arms or legs: nothing to move, and nothing goes wrong.
    let model = figure_with(|_| {}).expect("loads");
    let mut idle = Idle::new(Pose::relaxed(&model), 5);
    assert_eq!(idle.gesture(), None);
    for (gesture, style) in Gesture::ALL.into_iter().flat_map(|g| BOTH.map(|s| (g, s))) {
        idle.play(gesture, style);
        let mut frames = 0;
        while idle.gesture() == Some(gesture) {
            let pose = idle.step(&model, FRAME, VIEWER).0;
            assert!(pose.world.iter().all(|place| place.is_finite()));
            frames += 1;
        }
        assert_eq!(idle.gesture(), None);
        assert!((45..200).contains(&frames), "{gesture:?}: {frames}");
    }
    idle.play(Gesture::Wave, Style::Male);
    idle.step(&model, FRAME, VIEWER);
    idle.play(Gesture::Bow, Style::Female);
    assert_eq!(idle.gesture(), Some(Gesture::Bow));
}

#[test]
fn each_gesture_looks_like_what_it_is() {
    each(models(), |model| {
        let name = &model.info.title;
        let still = film(&model, false, &[], Vec3::ZERO);
        let [left, right, head] = ["leftHand", "rightHand", "head"]
            .map(|bone| move |model: &Model, pose: &Pose| at(model, pose, bone));
        for gesture in Gesture::ALL {
            let poses = film(&model, false, &[(30, gesture, Style::Male)], Vec3::ZERO);
            let what = format!("{name}: {gesture:?}");
            // Its middle; the arms are up by then.
            let pose = &poses[30 + (gesture.seconds(Style::Male) * 14.0) as usize];
            let shoulder = at(&model, pose, "rightUpperArm");
            let (left, right, head) = (left(&model, pose), right(&model, pose), head(&model, pose));
            let angles = |pose: &Pose| {
                let to = turned(&model, &still[0], pose, "head") * Vec3::Z;
                [to.x, to.y].map(|part| part.asin().to_degrees())
            };
            let range = |which: usize| {
                let all = poses[30..80].iter().map(|pose| angles(pose)[which]);
                let (low, high) = all.fold((90.0_f32, -90.0_f32), |(a, b), x| (a.min(x), b.max(x)));
                high - low
            };
            match gesture {
                Gesture::Wave => {
                    assert!(right.y > shoulder.y + 0.05, "{what}: {right} {shoulder}");
                    let sides = poses[45..90]
                        .iter()
                        .map(|pose| at(&model, pose, "rightHand").x);
                    let sides: Vec<f32> = sides.collect();
                    let turns = sides
                        .windows(3)
                        .filter(|x| (x[1] - x[0]) * (x[2] - x[1]) < 0.0)
                        .count();
                    assert!(turns >= 3, "{what}: {turns}");
                }
                Gesture::Nod => assert!(range(1) > 12.0, "{what}: {}", range(1)),
                Gesture::Shake => assert!(range(0) > 20.0, "{what}: {}", range(0)),
                Gesture::Shrug => {
                    let up = shoulder.y - at(&model, &still[0], "rightUpperArm").y;
                    assert!(up > 0.01, "{what}: {up}");
                    assert!(left.x - right.x > 0.5, "{what}: hands out");
                }
                Gesture::Think => {
                    assert!((right.x - head.x).abs() < 0.12, "{what}: {right} {head}");
                    assert!(right.y > shoulder.y - 0.08, "{what}: {right} {shoulder}");
                    assert!(right.z > head.z, "{what}");
                }
                Gesture::Point => {
                    assert!(right.z > shoulder.z + 0.3, "{what}: {right} {shoulder}");
                    let tip = |finger: &str| {
                        let tip = at(&model, pose, &format!("right{finger}Distal"));
                        tip.distance(right)
                    };
                    assert!(tip("Index") > 1.3 * tip("Middle"), "{what}");
                }
                Gesture::Bow => {
                    let ahead = head.z - at(&model, &still[0], "head").z;
                    assert!(ahead > 0.15, "{what}: {ahead}");
                }
                Gesture::ArmsCrossed => {
                    let tips = ["left", "right"]
                        .map(|side| at(&model, pose, &format!("{side}MiddleDistal")));
                    assert!(tips[0].x < tips[1].x, "{what}: {tips:?}");
                }
            }
            // Back to what it would have been doing anyway.
            for bone in ["head", "leftHand", "rightHand", "rightIndexDistal"] {
                let off = at(&model, &poses[239], bone).distance(at(&model, &still[209], bone));
                assert!(off < 0.12, "{what}: {bone} is {off} off");
            }
        }
    });
}

#[test]
fn a_woman_does_each_of_them_in_another_way() {
    each(models(), |model| {
        for gesture in Gesture::ALL {
            let [his, hers] =
                BOTH.map(|style| film(&model, false, &[(30, gesture, style)], Vec3::ZERO));
            let far = |bone: &str| {
                let pairs = his.iter().zip(&hers);
                let far = pairs.map(|(a, b)| {
                    let by = turned(&model, a, b, bone).to_axis_angle().1.abs();
                    by.min(std::f32::consts::TAU - by).to_degrees()
                });
                far.fold(0.0, f32::max)
            };
            let most = far("head").max(far("rightLowerArm"));
            assert!(most > 5.0, "{}: {gesture:?} {most}", model.info.title);
        }
    });
}

#[test]
fn nothing_jumps_and_the_feet_stay() {
    let mut plays: Vec<Vec<(usize, Gesture, Style)>> = Gesture::ALL
        .iter()
        .flat_map(|one| BOTH.map(|style| vec![(30, *one, style)]))
        .collect();
    let single = plays.len();
    // Each one interrupted by each other one.
    for first in Gesture::ALL {
        let others = Gesture::ALL.iter().enumerate();
        plays.push(
            others
                .flat_map(|(at, next)| {
                    let start = 30 + 48 * at;
                    let (one, other) = (BOTH[at % 2], BOTH[at / 2 % 2]);
                    [(start, first, one), (start + 24, *next, other)]
                })
                .collect(),
        );
    }
    each(
        models().into_iter().enumerate().collect(),
        |(which, model)| {
            let name = &model.info.title;
            let rest = Pose::relaxed(&model);
            for (at_play, plays) in plays.iter().enumerate() {
                // The long ones are shared by the characters.
                if at_play >= single && at_play % 2 != which % 2 {
                    continue;
                }
                let moved = Vec3::X * if at_play % 2 == 0 { 0.0 } else { 0.8 };
                let poses = film(&model, at_play % 3 == 0, plays, moved);
                let mut before = Vec3::ZERO;
                for (frame, pair) in poses.windows(2).enumerate() {
                    let what = || format!("{name}: {plays:?} at {frame}");
                    for bone in [
                        "leftUpperArm",
                        "leftLowerArm",
                        "leftHand",
                        "rightUpperArm",
                        "rightLowerArm",
                        "rightHand",
                        "rightIndexDistal",
                        "head",
                        "chest",
                    ] {
                        let step = at(&model, &pair[0], bone).distance(at(&model, &pair[1], bone));
                        assert!(step < 0.16, "{}: {bone} jumps {step}", what());
                        let turn = |pose: &Pose| {
                            pose.world[model.bones[bone]]
                                .to_scale_rotation_translation()
                                .1
                        };
                        let angle = turn(&pair[0]).angle_between(turn(&pair[1])).to_degrees();
                        assert!(angle < 40.0, "{}: {bone} turns {angle}", what());
                    }
                    // No jerks either.
                    let step =
                        at(&model, &pair[1], "rightHand") - at(&model, &pair[0], "rightHand");
                    assert!(
                        step.distance(before) < 0.052,
                        "{}: jerk {}",
                        what(),
                        step.distance(before)
                    );
                    before = step;
                    if moved == Vec3::ZERO {
                        for foot in ["leftFoot", "rightFoot"] {
                            let slid = at(&model, &pair[1], foot).distance(at(&model, &rest, foot));
                            assert!(slid < 0.003, "{}: {foot} slides {slid}", what());
                        }
                    }
                }
            }
        },
    );
}

/// How deep the hands and forearms are in the body, in metres, and which joint is.
fn deepest(model: &Model, pose: &Pose) -> (f32, String) {
    deepest_of(model, pose, |_| true)
}

/// The same for the joints that `count`.
pub fn deepest_of(model: &Model, pose: &Pose, count: impl Fn(&str) -> bool) -> (f32, String) {
    let points = stance::without_arms(pose, model);
    let mut worst = (0.0, String::new());
    for side in ["left", "right"] {
        let place = |name: &str| {
            model
                .bones
                .get(&format!("{side}{name}"))
                .map(|n| pose.position(*n))
        };
        let (Some(elbow), Some(hand)) = (place("LowerArm"), place("Hand")) else {
            continue;
        };
        let mut places: Vec<(String, Vec3)> = [0.25, 0.5, 0.75, 1.0]
            .map(|part| (format!("{side} forearm {part}"), elbow.lerp(hand, part)))
            .into();
        for finger in ["Index", "Middle", "Ring", "Little"] {
            for joint in ["Proximal", "Intermediate", "Distal"] {
                let joint = format!("{finger}{joint}");
                places.extend(place(&joint).map(|at| (format!("{side}{joint}"), at)));
            }
        }
        for (what, place) in places.into_iter().filter(|(what, _)| count(what)) {
            // Inside is where there is body on all four sides.
            let mut around = [0.0_f32; 4];
            for point in &points {
                let by = *point - place;
                if by.y.abs() < 0.012 && by.x.abs() < 0.012 {
                    around[0] = around[0].max(by.z);
                    around[1] = around[1].max(-by.z);
                }
                if by.y.abs() < 0.012 && by.z.abs() < 0.012 {
                    around[2] = around[2].max(by.x);
                    around[3] = around[3].max(-by.x);
                }
            }
            let deep = around.into_iter().fold(f32::MAX, f32::min);
            if deep > worst.0 {
                worst = (deep, what);
            }
        }
    }
    worst
}

/// The least room between the two forearms and hands, in metres.
fn between(model: &Model, pose: &Pose) -> f32 {
    let arm = |side: &str| -> Vec<Vec3> {
        let [elbow, hand, tip] = ["LowerArm", "Hand", "MiddleDistal"]
            .map(|bone| at(model, pose, &format!("{side}{bone}")));
        let parts = (0..=20).map(|part| part as f32 / 20.0);
        parts
            .flat_map(|part| [elbow.lerp(hand, part), hand.lerp(tip, part)])
            .collect()
    };
    let right = arm("right");
    let pairs = arm("left")
        .into_iter()
        .flat_map(|a| right.iter().map(move |b| a.distance(*b)));
    pairs.fold(f32::MAX, f32::min)
}

#[test]
fn hands_and_arms_stay_out_of_the_body() {
    each(models(), |model| {
        let name = &model.info.title;
        let mut wrong = Vec::new();
        // Pushed around, a hanging hand may come near the hip; that is not the gesture's doing.
        let hanging = [Vec3::ZERO, Vec3::X].map(|moved| {
            let poses = film(&model, false, &[], moved);
            let deep = poses.iter().skip(33).step_by(3);
            let deep = deep.map(|pose| deepest(&model, pose).0);
            deep.fold(0.0, f32::max)
        });
        for gesture in Gesture::ALL {
            // Folded arms are looked at in `tests_fold.rs`.
            if matches!(
                gesture,
                Gesture::Nod | Gesture::Shake | Gesture::ArmsCrossed
            ) {
                continue;
            }
            for (moved, style, hanging) in [
                (Vec3::ZERO, Style::Male, hanging[0]),
                (Vec3::X, Style::Male, hanging[1]),
                (Vec3::ZERO, Style::Female, hanging[0]),
            ] {
                let poses = film(&model, true, &[(30, gesture, style)], moved);
                let end = 30 + (gesture.seconds(style) * 30.0) as usize;
                let (mut worst, mut when, mut room) = ((0.0, String::new()), 0, (f32::MAX, 0));
                for frame in (33..end + 6).step_by(6) {
                    let deep = deepest(&model, &poses[frame]);
                    let now = between(&model, &poses[frame]);
                    if now < room.0 {
                        room = (now, frame);
                    }
                    if deep.0 > worst.0 {
                        (worst, when) = (deep, frame);
                    }
                }
                println!(
                    "{name}: {gesture:?} {style:?} {moved}: {worst:?} at {when}, arms {room:?}"
                );
                // Her hands lie on each other for a bow, and hold the elbow for thinking.
                // They sink into a wide coat, as folded arms do.
                let apart = style == Style::Male;
                let most = if apart { hanging + 0.015 } else { 0.04 };
                if worst.0 > most || (apart && room.0 < 0.025) {
                    wrong.push(format!(
                        "{gesture:?} {style:?} {moved}: {worst:?} at {when}, arms {room:?}"
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{name}: {wrong:#?}");
    });
}
