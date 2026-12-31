//! Wings and tails: bones that an outfit brings itself.

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use serde_json::{Value, json};

use crate::limbs::Limb;
use crate::model::Model;
use crate::pose::Pose;
use crate::tests_outfit::{person, shirt};
use crate::{Clip, Idle, Moves, add_outfit, ready, ready_worn};

const FRAME: f32 = 1.0 / 30.0;

/// A shirt whose point 1 hangs on a bone of its own at the end of the upper arm.
fn winged(name: &str) -> Vec<u8> {
    shirt(|root| root["nodes"][3]["name"] = json!(name))
}

fn node(model: &Model, name: &str) -> usize {
    let found = model.nodes.iter().position(|node| node.name == name);
    found.expect("a bone")
}

fn run(idle: &mut Idle, model: &Model, seconds: f32) -> Pose {
    let mut pose = None;
    for _ in 0..(seconds / FRAME) as usize {
        pose = Some(idle.step(model, FRAME, Vec3::new(0.0, 1.5, 5.0)).0);
    }
    pose.expect("one step")
}

fn told(model: &Model, bones: Value) -> Clip {
    let motion = json!({ "steps": [{ "seconds": 0.2, "bones": bones }] });
    let motion: Moves = serde_json::from_value(motion).expect("reads");
    let mut clip = motion.clip(model).expect("fits");
    clip.hold = true;
    clip
}

fn own(pose: &Pose, model: &Model, name: &str) -> f32 {
    let node = node(model, name);
    pose.local[node]
        .rotation
        .angle_between(model.nodes[node].rest.rotation)
}

#[test]
fn an_outfit_brings_the_bones_of_its_wings() {
    let mut model = person();
    let (nodes, before) = (model.nodes.len(), Pose::rest(&model));
    add_outfit(&mut model, "Demon", &winged("Wing_L_1")).expect("fits");
    // One bone and the mesh.
    assert_eq!(model.nodes.len(), nodes + 2);
    let wing = node(&model, "Wing_L_1");
    let holder = model.bones["leftUpperArm"];
    assert_eq!(model.nodes[wing].parent, Some(holder));
    assert_eq!(model.nodes[wing].outfit, Some(0));
    let mut pose = Pose::rest(&model);
    let elbow = model.bones["leftLowerArm"];
    assert!(pose.position(wing).distance(before.position(elbow)) < 1e-5);
    // It goes where the body goes.
    pose.turn(&model, holder, Quat::from_rotation_z(-1.0));
    assert!(pose.position(wing).distance(pose.position(elbow)) < 1e-5);
    assert!(pose.position(wing).distance(before.position(elbow)) > 0.1);
}

#[test]
fn wings_in_the_wrong_place_change_nothing() {
    let mut model = person();
    let before = format!("{model:?}");
    let file = shirt(|root| {
        root["nodes"][3]["name"] = json!("Wing_L_1");
        root["nodes"][2]["name"] = json!("Wing_L_0");
        root["nodes"][0]["name"] = json!("somebody");
    });
    let error = add_outfit(&mut model, "Demon", &file).expect_err("refused");
    assert!(
        error.to_string().contains("no bone named somebody"),
        "{error}"
    );
    let file = shirt(|root| {
        root["nodes"][3]["name"] = json!("Wing_L_1");
        root["nodes"][0]["translation"] = json!([0, 1.03, 0]);
    });
    let error = add_outfit(&mut model, "Demon", &file).expect_err("refused");
    assert!(error.to_string().contains("another body"), "{error}");
    let file = shirt(|root| {
        let nodes = root["nodes"].as_array_mut().expect("a list");
        nodes[3]["name"] = json!("Wing_L_1");
        // A long row of bones between the arm and the wing.
        nodes[2]["children"] = json!([5]);
        for next in 6..106 {
            nodes.push(json!({ "name": "Wing_L_0", "children": [next] }));
        }
        nodes[104]["children"] = json!([3]);
    });
    let error = add_outfit(&mut model, "Demon", &file).expect_err("refused");
    assert!(error.to_string().contains("too many bones"), "{error}");
    assert_eq!(format!("{model:?}"), before);
}

#[test]
fn outfits_may_give_their_wings_the_same_names() {
    let mut model = person();
    for name in ["Demon", "Angel"] {
        add_outfit(&mut model, name, &winged("Wing_L_1")).expect("fits");
    }
    let wings: Vec<usize> = (0..model.nodes.len())
        .filter(|at| model.nodes[*at].name == "Wing_L_1")
        .collect();
    assert_eq!(wings.len(), 2);
    let mut idle = Idle::new(Pose::rest(&model), 1);
    let clip = told(&model, json!({ "wing_l_1": [0, 60, 0] }));
    idle.drive.play(&model, clip);
    let pose = run(&mut idle, &model, 1.0);
    let turns = wings.iter().map(|at| pose.local[*at].rotation);
    let turned = |turn: Quat| (turn.angle_between(Quat::IDENTITY).to_degrees() - 60.0).abs() < 0.1;
    assert!(turns.into_iter().all(turned), "both are told");
    assert!(idle.drive.release_one(&model, "Wing_L_1"));
    run(&mut idle, &model, 1.0);
    assert!(!idle.drive.acts(), "both are let go");
}

#[test]
fn wings_fold_stay_folded_and_open_again() {
    let mut model = person();
    let says = ready(&model, "wings-fold")
        .expect_err("no wings")
        .to_string();
    assert!(says.contains("no wings"), "{says}");
    add_outfit(&mut model, "Demon", &winged("Wing_L_1")).expect("fits");
    let worn = BTreeSet::new();
    let off = BTreeSet::from([1]);
    assert!(Limb::Wings.shows(&model, &worn) && !Limb::Tail.shows(&model, &worn));
    assert!(!Limb::Wings.shows(&model, &off));
    assert!(ready_worn(&model, "wings-flap", &off).is_err(), "not worn");
    assert!(ready_worn(&model, "tail-swish", &worn).is_err(), "no tail");

    let mut idle = Idle::new(Pose::rest(&model), 1);
    let play = |idle: &mut Idle, name: &str| {
        idle.drive
            .play(&model, ready_worn(&model, name, &worn).expect(name));
    };
    let folded = |pose: &Pose| own(pose, &model, "Wing_L_1") > 0.6;
    play(&mut idle, "wings-fold");
    assert!(folded(&run(&mut idle, &model, 4.0)));
    // Another motion, and a gesture in the middle of it, leave them folded.
    play(&mut idle, "look-around");
    assert!(folded(&run(&mut idle, &model, 0.5)));
    idle.drive.release_body(&model);
    assert!(folded(&run(&mut idle, &model, 2.0)));
    assert!(!idle.drive.plays());
    idle.drive.release();
    assert!(!folded(&run(&mut idle, &model, 2.0)));
    // A flap goes back by itself, also when it is cut short.
    play(&mut idle, "wings-flap");
    run(&mut idle, &model, 0.5);
    idle.drive.release_body(&model);
    run(&mut idle, &model, 1.0);
    assert!(!idle.drive.acts());
}

#[test]
fn wings_and_tails_stir_by_themselves_unless_swaying_is_off() {
    for name in ["Wing_L_1", "Tail_1"] {
        let mut model = person();
        add_outfit(&mut model, "Demon", &winged(name)).expect("fits");
        let most = |sways: bool| {
            let mut idle = Idle::new(Pose::rest(&model), 1);
            idle.switches.set("swaying", sways).expect("a switch");
            let each = (0..300).map(|_| own(&run(&mut idle, &model, 0.034), &model, name));
            each.fold(0.0, f32::max).to_degrees()
        };
        assert!((1.5..12.0).contains(&most(true)), "{name}: {}", most(true));
        assert!(most(false) < 0.1, "{name}: {}", most(false));
    }
}

#[test]
fn only_names_of_limbs_count() {
    assert_eq!(Limb::of("WING_R_Finger2_Tip"), Some(Limb::Wings));
    assert_eq!(Limb::of("tail_3"), Some(Limb::Tail));
    for name in ["wing", "tail", "Winger", "Hair_Tail_1", "wi", "wïng_1"] {
        assert_eq!(Limb::of(name), None, "{name}");
    }
}
