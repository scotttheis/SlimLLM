use serde_json::json;

use super::*;
use crate::pose::Pose;
use crate::spring::{STEP, Swing, Travel};
use crate::tests_outfit::{person, shirt};
use crate::{Idle, add_outfit};

/// A shirt whose point 1 hangs on `sway_tie_1` at the end of the upper arm, with a tip that
/// holds nothing.
fn tie(tip: bool) -> Vec<u8> {
    shirt(|root| {
        let nodes = root["nodes"].as_array_mut().expect("a list");
        nodes[3]["name"] = json!("sway_tie_1");
        if tip {
            nodes[3]["children"] = json!([nodes.len()]);
            nodes.push(json!({ "name": "sway_tie_end", "translation": [0.05, -0.2, 0] }));
        }
    })
}

fn node(model: &Model, name: &str) -> usize {
    let found = model.nodes.iter().position(|node| node.name == name);
    found.unwrap_or_else(|| panic!("no bone {name}"))
}

#[test]
fn an_outfit_brings_its_own_swaying_bones() {
    let mut model = person();
    let own = model.springs.joints.len();
    add_outfit(&mut model, "School", &tie(true)).expect("fits");
    let (first, end) = (node(&model, "sway_tie_1"), node(&model, "sway_tie_end"));
    assert_eq!(model.nodes[first].parent, Some(model.bones["leftUpperArm"]));
    assert_eq!(model.nodes[end].parent, Some(first));
    let joints = &model.springs.joints[own..];
    let [joint] = joints else {
        panic!("one joint, the tip has none: {joints:?}");
    };
    assert_eq!((joint.node, joint.outfit), (first, Some(0)));
    assert!((joint.tail - Vec3::new(0.05, -0.2, 0.0)).length() < 1e-6);
    assert_eq!(joint.stiffness, 1.0);
}

#[test]
fn it_swings_only_while_it_is_worn_and_never_into_the_body() {
    let mut model = person();
    add_outfit(&mut model, "School", &tie(true)).expect("fits");
    add_outfit(&mut model, "Work", &tie(true)).expect("fits");
    let ends: Vec<usize> = (0..model.nodes.len())
        .filter(|&at| model.nodes[at].name == "sway_tie_end")
        .collect();
    let rest = Pose::rest(&model);
    let mut pose = rest.clone();
    let mut swing = Swing::settled(&model, &mut pose);
    let mut swings = |outfit: Option<usize>| {
        swing.wear(&model, outfit);
        let mut most = [0.0_f32; 2];
        for at in 0..400 {
            // Shaken to both sides, then left alone.
            let along = match at {
                0..10 => Vec3::NEG_X * 0.03,
                10..20 => Vec3::X * 0.03,
                _ => Vec3::ZERO,
            };
            swing.step(&model, &mut pose, STEP, Travel { along, turn: 0.0 });
            for (most, &end) in most.iter_mut().zip(&ends) {
                let off = pose.position(end) - rest.position(end);
                assert!(off.x > -0.005, "into the body: {off}");
                *most = most.max(off.length());
            }
        }
        for &end in &ends {
            let off = pose.position(end).distance(rest.position(end));
            assert!(off < 0.03, "it lies as it was made again: {off}");
        }
        most.map(|most| most > 0.03)
    };
    assert_eq!(swings(None), [false, false]);
    assert_eq!(swings(Some(0)), [true, false]);
    assert_eq!(swings(Some(1)), [false, true]);
    assert_eq!(swings(None), [false, false], "taken off");
}

#[test]
fn a_look_tells_the_moving_character_what_is_worn() {
    let mut model = person();
    add_outfit(&mut model, "School", &tie(true)).expect("fits");
    let first = node(&model, "sway_tie_1");
    let mut look = crate::look::Look::default();
    let mut turns = |outfit: Option<usize>| {
        look.wear(&model, outfit, &[]);
        assert_eq!((look.outfit(), look.fresh().outfit()), (outfit, outfit));
        let mut idle = Idle::new(Pose::rest(&model), 1);
        idle.wear(&model, look.outfit());
        let mut most = 0.0_f32;
        for at in 0..60 {
            if at < 10 {
                idle.push(Travel {
                    along: Vec3::NEG_X * 0.03,
                    turn: 0.0,
                });
            }
            let pose = idle.step(&model, STEP, Vec3::new(0.0, 1.5, 5.0)).0;
            let own = model.nodes[first].rest.rotation;
            most = most.max(pose.local[first].rotation.angle_between(own));
        }
        most
    };
    let worn = turns(Some(0));
    assert!(worn > 0.03, "it sways: {worn}");
    assert!(turns(None) < 0.01);
}

#[test]
fn the_card_changes_a_chain_and_says_what_it_cannot() {
    let mut model = person();
    add_outfit(&mut model, "School", &tie(true)).expect("fits");
    let how = Sway {
        stiffness: 0.25,
        ..Sway::default()
    };
    let told = BTreeMap::from([("sway_tie_1".to_owned(), how), ("sway_hat".into(), how)]);
    let wrong = sway(&mut model, 0, &told);
    assert!(
        wrong.len() == 1 && wrong[0].contains("sway_hat"),
        "{wrong:?}"
    );
    let joints = model.springs.joints.iter();
    let own: Vec<_> = joints.filter(|joint| joint.outfit == Some(0)).collect();
    assert!(own.len() == 1 && own[0].stiffness == 0.25, "{own:?}");

    let mut model = person();
    add_outfit(&mut model, "School", &tie(false)).expect("fits");
    let wrong = sway(&mut model, 0, &BTreeMap::new());
    assert!(wrong[0].contains("does not sway"), "{wrong:?}");
}

#[test]
fn only_names_that_begin_with_sway_count() {
    assert!(is("sway_tie_1") && is("SWAY_Badge"));
    assert!(!is("TieSway_1") && !is("sway") && !is("swaying"));
}
