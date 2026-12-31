//! Red cheeks, for characters whose file has none: how much each point of the face takes on.

use glam::{Mat4, Vec3};

use crate::model::{Expression, Model};
use crate::pose::Pose;

/// The faces made here: the cheeks only, and the whole face as after a run.
pub const BLUSH: [&str; 2] = ["blush", "flush"];
/// Measured in the distance between the eyes: from an eye to the middle of the cheek...
const DOWN: f32 = 0.62;
const OUT: f32 = 0.16;
/// ...and how far the red goes from there; the nose and the brow take some of a flush too.
const CHEEK: f32 = 0.56;
const FACE: f32 = 1.25;

/// For every part and point how much it reddens with each of [`BLUSH`]; empty for a part that
/// is not the face.
pub type Reds = Vec<Vec<[f32; 2]>>;

/// Where every point of a part is, standing with its arms out.
fn places(model: &Model, pose: &Pose, part: usize) -> Vec<Vec3> {
    let part = &model.parts[part];
    let joints: Vec<Mat4> = pose.joints(model, part).collect();
    let points = part.positions.iter().enumerate();
    points
        .map(|(i, point)| {
            let held = part.joints[i].iter().zip(part.weights[i]);
            held.filter(|(_, weight)| *weight > 0.0)
                .map(|(joint, weight)| {
                    weight * joints[usize::from(*joint)].transform_point3(*point)
                })
                .sum()
        })
        .collect()
}

/// The middle of what the first of these faces moves.
fn middle(model: &Model, all: &[Vec<Vec3>], names: [&str; 2]) -> Option<Vec3> {
    let face = names.iter().find_map(|name| model.expression(name))?;
    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
    for &(node, shape, _) in &face.morphs {
        for (at, part) in model.parts.iter().enumerate() {
            if part.node != node {
                continue;
            }
            for (point, by, _) in part.morphs.get(shape).into_iter().flat_map(|m| &m.moves) {
                let much = by.length();
                sum += all[at][*point as usize] * much;
                count += much;
            }
        }
    }
    (count > 0.0).then(|| sum / count)
}

fn soft(far: f32, reach: f32) -> f32 {
    let part = (1.0 - far / reach).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// Gives the character the faces [`BLUSH`], and returns what they redden. Nothing for a file
/// that has such a face of its own, or whose eyes cannot be found.
pub fn add_blush(model: &mut Model) -> Reds {
    if BLUSH.iter().any(|name| model.face(name).is_some()) {
        return Reds::new();
    }
    let pose = Pose::rest(model);
    let all: Vec<_> = (0..model.parts.len())
        .map(|part| places(model, &pose, part))
        .collect();
    let left = middle(model, &all, ["blinkLeft", "eyeBlinkLeft"]);
    let right = middle(model, &all, ["blinkRight", "eyeBlinkRight"]);
    let (Some(left), Some(right)) = (left, right) else {
        return Reds::new();
    };
    let wide = left.distance(right);
    if wide < 1e-3 {
        return Reds::new();
    }
    let out = (left - right) / wide;
    let cheeks = [(left, 1.0), (right, -1.0)]
        .map(|(eye, side)| eye + out * (side * OUT * wide) - Vec3::Y * (DOWN * wide));
    let near = |at: &Vec3, to: &Vec3| at.truncate().distance(to.truncate());
    // The skin is what lies foremost there, of the parts whose shape a face changes.
    let foremost = |part: usize| {
        let points = all[part].iter();
        let points = points.filter(|at| cheeks.iter().any(|to| near(at, to) < 0.25 * wide));
        points.map(|at| at.z).fold(f32::MIN, f32::max)
    };
    let faces = (0..model.parts.len()).filter(|at| !model.parts[*at].morphs.is_empty());
    let skin = faces
        .map(|part| (foremost(part), part))
        .filter(|(z, _)| *z > f32::MIN)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, skin)) = skin else {
        return Reds::new();
    };
    let material = model.parts[skin].material;
    // Onto the surface.
    let cheeks = cheeks.map(|to| {
        let points = all[skin].iter().filter(|at| near(at, &to) < 0.25 * wide);
        let z = points.map(|at| at.z).fold(f32::MIN, f32::max);
        if z > f32::MIN { to.with_z(z) } else { to }
    });
    let nose = cheeks[0].midpoint(cheeks[1]);
    let reds = model.parts.iter().zip(&all).map(|(part, points)| {
        if part.prop || part.material != material {
            return Vec::new();
        }
        let points = points.iter();
        points
            .map(|at| {
                let far = cheeks.map(|to| at.distance(to)).into_iter();
                let far = far.fold(f32::MAX, f32::min);
                let cheek = soft(far, CHEEK * wide);
                [cheek, cheek.max(0.6 * soft(at.distance(nose), FACE * wide))]
            })
            .collect()
    });
    let reds = reds.collect();
    model.shapes.extend(BLUSH.map(|name| Expression {
        name: name.into(),
        ..Expression::default()
    }));
    reds
}

/// How red the cheeks and the face are with these faces.
#[must_use]
pub fn redness(faces: &[(String, f32)]) -> [f32; 2] {
    BLUSH.map(|red| {
        let found = faces.iter().filter(|(name, _)| name == red);
        found.map(|(_, strength)| strength.clamp(0.0, 1.0)).sum()
    })
}
