//! A foam hammer for the right hand, made here so that no file is needed. It belongs to no
//! character: only motions that ask for it show it.

use std::f32::consts::TAU;

use glam::{Mat4, Vec3};

use crate::model::{AlphaMode, Material, Model, Node, Part, Shading, Transform};
use crate::pose::Pose;

const SIDES: u16 = 28;
/// The upper arm the sizes are made for, in metres.
const ARM: f32 = 0.24;

/// A ring of the outline: how far along, how wide.
type Ring = (f32, f32);

/// A round body around `axis`, from its outline.
fn round(from: Vec3, axis: Vec3, rings: &[Ring]) -> Part {
    let (one, two) = axis.any_orthonormal_pair();
    let mut part = Part {
        prop: true,
        ..Part::default()
    };
    for pair in rings.windows(2) {
        let [(low, thin), (high, wide)] = [pair[0], pair[1]];
        // Straight up from the surface between the two rings.
        let (along, out) = (thin - wide, high - low);
        for side in 0..SIDES {
            let start = part.positions.len() as u32;
            for (at, step) in [(low, side), (low, side + 1), (high, side + 1), (high, side)]
                .into_iter()
                .zip([thin, thin, wide, wide])
                .map(|((at, side), radius)| ((at, radius), side))
            {
                let angle = TAU * f32::from(step) / f32::from(SIDES);
                let away = one * angle.cos() + two * angle.sin();
                part.positions.push(from + axis * at.0 + away * at.1);
                let normal = (away * out + axis * along).normalize_or(axis);
                part.normals.push(normal);
            }
            part.indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        }
    }
    let count = part.positions.len();
    part.uvs = vec![[0.0; 2]; count];
    part.joints = vec![[0; 4]; count];
    part.weights = vec![[1.0, 0.0, 0.0, 0.0]; count];
    part
}

fn paint(name: &str, [red, green, blue]: [f32; 3]) -> Material {
    Material {
        name: name.to_owned(),
        color: [red, green, blue, 1.0],
        color_texture: None,
        glow: [0.0; 3],
        glow_texture: None,
        alpha: AlphaMode::Opaque,
        double_sided: true,
        depth_write: true,
        queue: 0,
        detail_texture: None,
        detail: 1.0,
        roughness: 0.6,
        shading: Shading::Soft,
    }
}

/// Puts the hammer into the right hand, for characters that have one. It is one of
/// [`Model::parts`] with `prop` set, and drawn only when it is not hidden.
pub fn add_hammer(model: &mut Model) {
    let bone = |name: &str| model.bones.get(name).copied();
    let (Some(hand), Some(arm), Some(elbow)) = (
        bone("rightHand"),
        bone("rightUpperArm"),
        bone("rightLowerArm"),
    ) else {
        return;
    };
    let rest = Pose::rest(model);
    let size = (rest.position(arm) - rest.position(elbow)).length() / ARM;
    let place = Mat4::from_translation(rest.position(hand)) * Mat4::from_scale(Vec3::splat(size));
    let (scale, rotation, translation) =
        (rest.world[hand].inverse() * place).to_scale_rotation_translation();
    let node = model.nodes.len();
    model.nodes.push(Node {
        name: "foam hammer".to_owned(),
        parent: Some(hand),
        rest: Transform {
            translation,
            rotation,
            scale,
        },
        ..Node::default()
    });
    model.order.push(node);
    // Arms straight out: the fingers point to -x and the thumb is in front.
    let up = Vec3::new(-0.5, 0.0, 0.87).normalize();
    let across = Vec3::new(0.87, 0.0, 0.5).normalize();
    let grip = Vec3::new(-0.085, -0.028, 0.0);
    let handle = round(
        grip - up * 0.08,
        up,
        &[(0.0, 0.0), (0.0, 0.013), (0.36, 0.013), (0.36, 0.0)],
    );
    let head = round(
        grip + up * 0.34 - across * 0.12,
        across,
        &[
            (0.0, 0.0),
            (0.0, 0.055),
            (0.012, 0.066),
            (0.05, 0.066),
            (0.07, 0.052),
            (0.17, 0.052),
            (0.19, 0.066),
            (0.228, 0.066),
            (0.24, 0.055),
            (0.24, 0.0),
        ],
    );
    let parts = [
        (handle, paint("hammer handle", [0.95, 0.62, 0.05])),
        (head, paint("hammer head", [0.85, 0.04, 0.05])),
    ];
    for (mut part, material) in parts {
        part.node = node;
        part.material = Some(model.materials.len());
        model.materials.push(material);
        model.parts.push(part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hammer_is_held_but_is_no_part_of_the_character() {
        let mut model = crate::tests::figure_with(|_| {}).expect("loads");
        let before = Pose::rest(&model).bounds(&model);
        let parts = model.parts.len();
        let hand = model.nodes.len() - 1;
        for name in ["rightHand", "rightUpperArm", "rightLowerArm"] {
            model.bones.entry(name.to_owned()).or_insert(hand);
        }
        *model.bones.get_mut("rightUpperArm").expect("an arm") = 0;
        add_hammer(&mut model);
        assert_eq!(model.parts.len(), parts + 2);
        let rest = Pose::rest(&model);
        assert_eq!(rest.bounds(&model).max, before.max);
        for part in &model.parts[parts..] {
            assert!(part.prop);
            assert!(part.normals.iter().all(|n| (n.length() - 1.0).abs() < 1e-3));
            let count = part.positions.len() as u32;
            assert!(part.indices.iter().all(|i| *i < count));
        }
    }
}
