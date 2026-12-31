//! Skin that smooths itself where it bends.

use glam::{Mat4, Quat, Vec3};

use crate::model::{Model, Node, Part, Skin};
use crate::supple::{Held, add};

const RINGS: usize = 41;
const ROUND: usize = 16;

/// A sleeve along x from -0.2 to 0.2 on two bones that meet in the middle, held raggedly there.
fn sleeve(reach: Option<f32>, far: &str) -> Model {
    let mut part = Part {
        skin: Some(0),
        ..Part::default()
    };
    for ring in 0..RINGS {
        for side in 0..ROUND {
            let along = ring as f32 * 0.01 - 0.2;
            let turn = side as f32 / ROUND as f32 * std::f32::consts::TAU;
            part.positions
                .push(Vec3::new(along, turn.cos() * 0.04, turn.sin() * 0.04));
            let ragged = if (ring + side) % 2 == 0 { 0.15 } else { -0.15 };
            let far = (along / 0.06 + 0.5 + ragged).clamp(0.0, 1.0);
            part.joints.push([0, 1, 0, 0]);
            part.weights.push([1.0 - far, far, 0.0, 0.0]);
            if ring + 1 < RINGS {
                let at = |r: usize, s: usize| (r * ROUND + s % ROUND) as u32;
                let corners = [at(ring, side), at(ring, side + 1), at(ring + 1, side)];
                part.indices.extend(corners);
                let corners = [
                    at(ring + 1, side),
                    at(ring, side + 1),
                    at(ring + 1, side + 1),
                ];
                part.indices.extend(corners);
            }
        }
    }
    let mut model = Model {
        nodes: vec![Node::default(), Node::default()],
        skins: vec![Skin {
            joints: vec![0, 1],
            inverse_bind: vec![Mat4::IDENTITY; 2],
        }],
        parts: vec![part],
        supple: reach,
        ..Model::default()
    };
    model.bones.insert("leftUpperArm".into(), 0);
    model.bones.insert(far.into(), 1);
    add(&mut model, 0);
    model
}

fn plain(part: &Part, joints: &[Mat4], at: usize) -> Vec3 {
    let held = part.joints[at].iter().zip(part.weights[at]);
    held.map(|(j, w)| w * joints[usize::from(*j)].transform_point3(part.positions[at]))
        .sum()
}

/// How far each point is from the middle of its neighbours along the sleeve, at most.
fn roughest(places: &[Vec3]) -> f32 {
    let inner = ROUND..places.len() - ROUND;
    inner
        .map(|at| places[at].distance((places[at - ROUND] + places[at + ROUND]) / 2.0))
        .fold(0.0, f32::max)
}

fn all(part: &Part, joints: &[Mat4]) -> Vec<Vec3> {
    let points = part.supple.iter().zip(&part.positions);
    points
        .map(|(held, point)| held.place(joints, *point))
        .collect()
}

#[test]
fn only_a_file_that_asks_gets_it() {
    assert!(sleeve(None, "leftLowerArm").parts[0].supple.is_empty());
    let model = sleeve(Some(0.02), "leftLowerArm");
    assert_eq!(model.parts[0].supple.len(), RINGS * ROUND);
}

#[test]
fn the_body_at_rest_is_not_changed() {
    let model = sleeve(Some(0.02), "leftLowerArm");
    let part = &model.parts[0];
    // Standing elsewhere and turned, as a whole, is still at rest.
    let there =
        Mat4::from_rotation_translation(Quat::from_rotation_y(3.0), Vec3::new(1.0, 2.0, 3.0));
    for (now, point) in all(part, &[there; 2]).iter().zip(&part.positions) {
        assert!(now.distance(there.transform_point3(*point)) < 1e-5);
    }
    for held in &part.supple {
        let whole: f32 = held.shares.iter().map(|share| share[3]).sum();
        assert!((whole - 1.0).abs() < 1e-4, "{whole}");
    }
}

#[test]
fn a_bent_joint_loses_its_crumples() {
    let model = sleeve(Some(0.02), "leftLowerArm");
    let part = &model.parts[0];
    let bent = [Mat4::IDENTITY, Mat4::from_rotation_z(1.2)];
    let before: Vec<Vec3> = (0..part.positions.len())
        .map(|at| plain(part, &bent, at))
        .collect();
    let (before, after) = (roughest(&before), roughest(&all(part, &bent)));
    assert!(after < before * 0.5, "{before} to {after}");
}

#[test]
fn hands_keep_their_plain_way() {
    let model = sleeve(Some(0.02), "leftHand");
    let part = &model.parts[0];
    let bent = [Mat4::IDENTITY, Mat4::from_rotation_z(1.0)];
    for at in 0..part.positions.len() {
        if part.weights[at][1] > 0.5 {
            let now = part.supple[at].place(&bent, part.positions[at]);
            assert!(now.distance(plain(part, &bent, at)) < 1e-5);
        }
    }
    assert_ne!(part.supple[0], Held::default());
}
