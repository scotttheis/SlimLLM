//! Being picked up and moved around.

use glam::Vec3;

use crate::carry::Carry;
use crate::model::Model;
use crate::pose::Pose;
use crate::tests::real_files;
use crate::{Idle, Travel};

const FRAME: f32 = 1.0 / 30.0;

fn along(x: f32, y: f32, z: f32) -> Travel {
    Travel {
        along: Vec3::new(x, y, z),
        turn: 0.0,
    }
}

/// Moved at this speed for 0.4 seconds, then left alone for four; every step.
fn film(model: &Model, by: Travel) -> Vec<Pose> {
    let mut idle = Idle::new(Pose::relaxed(model), 5);
    let each = Travel {
        along: by.along * FRAME,
        turn: by.turn * FRAME,
    };
    (0..132)
        .map(|at| {
            if at < 12 {
                idle.push(each);
            }
            idle.step(model, FRAME, Vec3::new(0.0, 1.6, 5.0)).0
        })
        .collect()
}

#[test]
fn everything_pushed_arrives_smoothly_and_nonsense_does_not() {
    let mut carry = Carry::default();
    // The mouse jumps every other step.
    let (mut total, mut steps) = (Vec3::ZERO, Vec::new());
    for at in 0..60 {
        if at < 20 && at % 2 == 0 {
            carry.push(along(0.1, 0.0, 0.0));
        }
        let now = carry.step(FRAME).along;
        total += now;
        steps.push(now.x);
    }
    assert!((total - Vec3::X).length() < 1e-3, "{total}");
    let middle = &steps[6..20];
    assert!(middle.iter().all(|step| (0.02..0.09).contains(step)));
    carry.push(along(f32::NAN, 0.0, 0.0));
    carry.push(Travel {
        along: Vec3::ZERO,
        turn: f32::INFINITY,
    });
    assert_eq!(carry.step(FRAME).turn, 0.0);
    carry.push(along(1000.0, 0.0, 0.0));
    assert!(carry.step(FRAME).along.x < 0.2, "a leap is no throw");
}

#[test]
fn it_leans_behind_swings_on_and_settles() {
    for file in real_files() {
        let model = crate::load(&file).unwrap();
        let name = &model.info.title;
        let still = film(&model, Travel::default());
        // How far a bone is from where it is without being moved, at each step.
        let off = |film: &[Pose], bone: &str| -> Vec<Vec3> {
            let node = model.bones[bone];
            let pairs = film.iter().zip(&still);
            pairs
                .map(|(a, b)| a.position(node) - b.position(node))
                .collect()
        };
        let slow = film(&model, along(0.4, 0.0, 0.0));
        let fast = film(&model, along(1.6, 0.0, 0.0));
        for film in [&slow, &fast] {
            for pair in film.windows(2) {
                for bone in ["head", "leftHand", "rightHand", "leftFoot"] {
                    let node = model.bones[bone];
                    let jump = pair[0].position(node).distance(pair[1].position(node));
                    assert!(jump < 0.16, "{name}: {bone} jumps {jump}");
                }
            }
        }
        let least = |film: &[Pose]| off(film, "head").iter().fold(0.0_f32, |a, b| a.min(b.x));
        assert!(least(&slow) < -0.01, "{name}: a slow drag is felt");
        assert!(least(&fast) < 1.8 * least(&slow), "{name}: a fast one more");
        assert!(off(&fast, "head").iter().any(|by| by.x > 0.005), "{name}");
        for bone in ["head", "leftHand", "rightHand", "leftFoot"] {
            let last = off(&fast, bone)[131];
            assert!(last.length() < 0.015, "{name}: {bone} is still {last} off");
        }
        // Arms do not go through the body, and the arm on the free side swings out.
        let widest = |bone, out: f32| {
            let off = off(&fast, bone);
            off.iter().fold(0.0_f32, |a, b| a.max(b.x * out))
        };
        assert!(widest("rightHand", -1.0) > 0.08, "{name}");
    }
}

#[test]
fn turned_it_looks_back_and_dropped_its_arms_go_up() {
    for file in real_files() {
        let model = crate::load(&file).unwrap();
        let front = |pose: &Pose| {
            let head = model.bones["head"];
            let turn = |pose: &Pose| pose.world[head].to_scale_rotation_translation().1;
            (turn(pose) * turn(&Pose::rest(&model)).inverse() * Vec3::Z).x
        };
        let turn = Travel {
            along: Vec3::ZERO,
            turn: 4.0,
        };
        let turned = film(&model, turn);
        assert!(front(&turned[10]) < -0.15, "{}", front(&turned[10]));
        let (still, dropped) = (
            film(&model, Travel::default()),
            film(&model, along(0.0, -2.0, 0.0)),
        );
        let wide = |pose: &Pose| {
            let [left, right] = ["leftHand", "rightHand"].map(|h| pose.position(model.bones[h]));
            left.x - right.x
        };
        assert!(wide(&dropped[12]) > wide(&still[12]) + 0.05);
    }
}
