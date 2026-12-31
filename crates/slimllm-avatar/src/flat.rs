//! Flat shoes on a character made to stand in heels: the feet are tipped level while such an
//! outfit is worn, and the whole body comes down so they stay on the floor. The character's
//! file is not touched.

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::pose::Pose;

/// How steeply the line from the ankle to the root of the toes falls in a flat shoe, in degrees.
const LEVEL: f32 = 16.0;

/// What turns the feet of one character level.
#[derive(Clone, Debug)]
pub struct FlatFeet {
    /// Turns of single bones, each in the bone's own directions.
    turns: Vec<(usize, Quat)>,
    /// The hips, and how they move in their parent's directions.
    hips: (usize, Vec3),
}

impl FlatFeet {
    /// `None` when the character has no such bones or already stands flat.
    #[must_use]
    pub fn of(model: &Model) -> Option<Self> {
        let rest = Pose::rest(model);
        let bone = |name: &str| model.bones.get(name).copied();
        let hips = bone("hips")?;
        let (mut turns, mut rise) = (Vec::new(), 0.0);
        for side in ["left", "right"] {
            let foot = bone(&format!("{side}Foot"))?;
            let toes = bone(&format!("{side}Toes"))?;
            let along = rest.position(toes) - rest.position(foot);
            let (length, level) = (along.length(), LEVEL.to_radians());
            let now = (-along.y / length.max(f32::EPSILON))
                .clamp(-1.0, 1.0)
                .asin();
            if now.is_nan() || now <= level {
                return None;
            }
            // Around the axis across the foot, so that the toes come up.
            let across = Vec3::Y
                .cross(Vec3::new(along.x, 0.0, along.z))
                .try_normalize()?;
            let up = Quat::from_axis_angle(across, level - now);
            let own = |node: usize, by: Quat| {
                let at = rest.rotation(node);
                (node, (at.inverse() * by * at).normalize())
            };
            turns.push(own(foot, up));
            turns.push(own(toes, up.inverse()));
            rise += length * (now.sin() - level.sin()) / 2.0;
        }
        let parent = model.nodes[hips].parent;
        let down = Vec3::new(0.0, -rise, 0.0);
        let down = parent.map_or(down, |parent| rest.inward(parent, down));
        Some(Self {
            turns,
            hips: (hips, down),
        })
    }

    /// Stands this pose on flat feet.
    pub fn apply(&self, model: &Model, pose: &mut Pose) {
        for &(node, by) in &self.turns {
            pose.turn_own(node, by);
        }
        let (hips, down) = self.hips;
        pose.move_own(hips, down);
        pose.update(model);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::real_files;

    #[test]
    fn a_character_in_heels_comes_down_on_level_feet() {
        for file in real_files() {
            let model = crate::load(&file).unwrap();
            let Some(flat) = FlatFeet::of(&model) else {
                continue;
            };
            let plain = Pose::rest(&model);
            let mut pose = plain.clone();
            flat.apply(&model, &mut pose);
            let at = |pose: &Pose, bone: &str| pose.position(model.bones[bone]);
            let along = at(&pose, "leftToes") - at(&pose, "leftFoot");
            let steep = (-along.y / along.length()).asin().to_degrees();
            assert!((steep - LEVEL).abs() < 0.5, "{}: {steep}", model.info.title);
            assert!(at(&pose, "hips").y < at(&plain, "hips").y);
            // The toes stay where the floor is.
            let fell = at(&plain, "leftToes").y - at(&pose, "leftToes").y;
            assert!(fell.abs() < 0.01, "{}: {fell}", model.info.title);
        }
    }
}
