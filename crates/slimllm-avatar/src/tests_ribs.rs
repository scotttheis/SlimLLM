//! Characters with ribs of their own breathe with the chest, and everything on them swings.

use glam::Vec3;
use serde_json::json;

use crate::model::Model;
use crate::pose::Pose;
use crate::spring::Travel;
use crate::tests::figure_with;
use crate::{Idle, load};

const FRAME: f32 = 1.0 / 60.0;
const AHEAD: Vec3 = Vec3::new(0.0, 1.6, 100.0);

fn node(model: &Model, name: &str) -> usize {
    let found = model.nodes.iter().position(|node| node.name == name);
    found.unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn ribs_move_with_the_breath_and_come_back() {
    let model = figure_with(|root| {
        root["nodes"][1]["children"] = json!([5]);
        let nodes = root["nodes"].as_array_mut().unwrap();
        nodes.push(json!({ "name": "Breath", "translation": [0.0, 0.05, 0.1] }));
    })
    .expect("loads");
    let mut idle = Idle::new(Pose::rest(&model), 3);
    let at = node(&model, "Breath");
    let away = (0..260).map(|_| {
        let (pose, _) = idle.step(&model, FRAME, AHEAD);
        (pose.local[at].translation - model.nodes[at].rest.translation).length()
    });
    let away: Vec<f32> = away.collect();
    let most = away.iter().copied().fold(0.0, f32::max);
    assert!(most > 0.005, "{most}");
    assert!(away[251] < most * 0.05, "{} of {most}", away[251]);
}

/// Only with `SLIMLLM_TEST_RIBS=<file.vrm>`: prints how far everything moves.
#[test]
fn a_real_character_with_ribs() {
    let Some(path) = std::env::var_os("SLIMLLM_TEST_RIBS") else {
        return;
    };
    let model = load(std::path::Path::new(&path)).expect("loads");
    let names = [
        "Breath",
        "Rib_L",
        "Bust_L_Tip",
        "Bust_R_Tip",
        "Belly_Tip",
        "Glute_L_Tip",
        "Hair07_End",
        "Hair01_End",
        "Skirt01_End",
        "Skirt08_End",
        "SwingHand_L_End",
        "SwingEar_L_End",
        "SwingBack_End",
        "Hand_L",
        "LowerArm_R",
        "LowerLeg_L",
        "Head",
        "Spine",
        "Hips",
    ];
    let at = names.map(|name| node(&model, name));
    let rest = Pose::relaxed(&model);
    let mut idle = Idle::new(rest.clone(), 1);
    let mut still = Idle::new(rest, 1);
    for _ in 0..240 {
        idle.step(&model, FRAME, AHEAD);
        still.step(&model, FRAME, AHEAD);
    }
    // Shaken to the left and right twice, then left alone; next to one that is not moved.
    let mut most = [0.0_f32; 19];
    let mut last = [0.0_f32; 19];
    for step in 0..360 {
        if step < 60 {
            let way = if (step / 15) % 2 == 0 { 1.0 } else { -1.0 };
            idle.push(Travel {
                along: Vec3::new(way * 0.02, 0.0, 0.0),
                turn: 0.0,
            });
        }
        let (a, _) = idle.step(&model, FRAME, AHEAD);
        let (b, _) = still.step(&model, FRAME, AHEAD);
        assert!(a.world.iter().all(|world| world.is_finite()));
        for (i, &node) in at.iter().enumerate() {
            let off = a.position(node).distance(b.position(node));
            most[i] = most[i].max(off);
            last[i] = off;
        }
    }
    for (i, name) in names.iter().enumerate() {
        println!(
            "shaken {name}: most {:.1} mm, after 5 s {:.2} mm",
            most[i] * 1e3,
            last[i] * 1e3
        );
    }
    // One breath, each bone seen from its parent.
    let mut idle = Idle::new(Pose::relaxed(&model), 1);
    let (mut low, mut high) = ([Vec3::MAX; 19], [Vec3::MIN; 19]);
    for _ in 0..252 {
        let (pose, _) = idle.step(&model, FRAME, AHEAD);
        for (i, &node) in at.iter().enumerate() {
            low[i] = low[i].min(pose.local[node].translation);
            high[i] = high[i].max(pose.local[node].translation);
        }
    }
    for i in 0..2 {
        println!(
            "breath {}: {:.1} mm",
            names[i],
            (high[i] - low[i]).length() * 1e3
        );
    }
}

/// Only with `SLIMLLM_TEST_RIBS`: how far the skirt folds when she is dragged about hard.
#[test]
fn a_skirt_dragged_about() {
    let Some(path) = std::env::var_os("SLIMLLM_TEST_RIBS") else {
        return;
    };
    let model = load(std::path::Path::new(&path)).expect("loads");
    let rows = ["2", "3", "4", "End"];
    let at = rows.map(|row| {
        (1..=16)
            .map(|i| node(&model, &format!("Skirt{i:02}_{row}")))
            .collect::<Vec<_>>()
    });
    let hips = model.bones["hips"];
    for (what, along, turn) in [
        ("aside", Vec3::X, 0.0),
        ("forward", Vec3::Z, 0.0),
        ("up", Vec3::Y, 0.0),
        ("turned", Vec3::ZERO, 1.0),
    ] {
        for (how, amount) in [("gently", 0.35), ("hard", 1.0)] {
            let mut idle = Idle::new(Pose::relaxed(&model), 1);
            let (mut apart, mut inward, mut folded) = (0.0_f32, f32::MAX, 0);
            let mut last = 0.0;
            let first = idle.step(&model, FRAME, AHEAD).0;
            for step in 0..300 {
                if step < 60 {
                    let way = if (step / 15) % 2 == 0 {
                        amount
                    } else {
                        -amount
                    };
                    idle.push(Travel {
                        along: along * way * 0.02,
                        turn: turn * way * 0.08,
                    });
                }
                let (pose, _) = idle.step(&model, FRAME, AHEAD);
                let mut now = 0.0_f32;
                for row in &at {
                    for i in 0..16 {
                        let [a, b] = [row[i], row[(i + 1) % 16]];
                        let far = |pose: &Pose| pose.position(a).distance(pose.position(b));
                        now = now.max(far(&pose) / far(&first));
                        let out = |pose: &Pose| {
                            (pose.world[hips]
                                .inverse()
                                .transform_point3(pose.position(a))
                                * Vec3::new(1.0, 0.0, 1.0))
                            .length()
                        };
                        inward = inward.min(out(&pose) / out(&first));
                        let side = |pose: &Pose, n: usize| pose.position(n) - pose.position(hips);
                        let up = |pose: &Pose| side(pose, a).cross(side(pose, b)).y;
                        folded += usize::from(up(&pose) * up(&first) < 0.0);
                    }
                }
                apart = apart.max(now);
                last = now;
            }
            if what == "aside" && amount < 0.5 {
                let pose = idle.step(&model, FRAME, AHEAD).0;
                for (r, row) in at.iter().enumerate() {
                    for i in 0..16 {
                        let far =
                            |p: &Pose| p.position(row[i]).distance(p.position(row[(i + 1) % 16]));
                        if far(&pose) / far(&first) > 1.5 || far(&first) < 0.02 {
                            println!(
                                "pair row {r} strip {} start {:.3} end {:.3}",
                                i + 1,
                                far(&first),
                                far(&pose)
                            );
                        }
                    }
                }
            }
            println!(
                "skirt {what} {how}: neighbours {apart:.2}x apart, {inward:.2} inward, {folded} folds, {last:.2} at the end"
            );
        }
    }
}

/// Only with `SLIMLLM_TEST_RIBS`: hands on the hips rest on what she wears.
#[test]
fn hands_on_hips_follow_the_skirt() {
    let Some(path) = std::env::var_os("SLIMLLM_TEST_RIBS") else {
        return;
    };
    let model = load(std::path::Path::new(&path)).expect("loads");
    let mut bare = crate::look::Look::default();
    if bare.show(&model, &["skirt".to_owned()], false).is_err() {
        return;
    }
    let dressed = crate::ready(&model, "hands-on-hips").expect("fits");
    let without = crate::ready_worn(&model, "hands-on-hips", bare.hidden()).expect("fits");
    assert_ne!(dressed, without);
}
