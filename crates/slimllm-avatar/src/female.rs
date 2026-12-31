//! The gestures as a woman does them: smaller and softer, with the elbows near the body and the
//! head a little to one side. Directions are as in `gesture.rs`.

use glam::Vec3;

use crate::fit::Fit;
use crate::gesture::{Aim, Arm, Gesture, Style, palm, swing};

/// How far she bows, in degrees.
pub const BOW: f32 = 27.0;

fn arm(upper: Vec3, fore: Vec3, along: Vec3, facing: Vec3, curl: [f32; 4]) -> Arm {
    Arm {
        level: 1.0,
        upper,
        fore,
        palm: palm(along, facing),
        curl,
    }
}

/// What she wants after `since` seconds. Thinking still needs the right hand put to the chin.
pub fn aim(gesture: Gesture, since: f32, fit: &Fit) -> Aim {
    let mut aim = Aim::default();
    let right = |x: f32, y: f32, z: f32| Vec3::new(-x, y, z);
    match gesture {
        Gesture::Wave => {
            // From the wrist, the forearm hardly moves.
            let to = 0.36 * swing(since - 0.35, 1.9);
            aim.head = [1.0, -3.0, 8.0];
            aim.back = [0.0, 0.0, -2.5];
            aim.arms[1] = arm(
                right(0.2, -0.93, 0.3),
                right(0.42 + 0.2 * to, 0.86, 0.36),
                right(0.16 + to, 1.0, 0.1),
                right(-0.15, 0.0, 1.0),
                [-0.75, -0.65, -0.5, -0.35],
            );
        }
        Gesture::Nod => aim.head = [4.0 + 6.0 * swing(since, 1.5), -2.0, 5.0],
        Gesture::Shake => {
            aim.head = [3.0, 10.0 * swing(since, 1.35), 4.0];
        }
        Gesture::Shrug => {
            aim.rise = 12.0;
            aim.head = [2.0, -3.0, 13.0];
            aim.back = [-1.0, 0.0, -2.0];
            for (side, out) in [1.0, -1.0].into_iter().enumerate() {
                let to = |x: f32, y: f32, z: f32| Vec3::new(x * out, y, z);
                aim.arms[side] = arm(
                    to(0.13, -0.97, 0.06),
                    to(0.62, -0.03, 0.76),
                    to(0.92, -0.06, 0.4),
                    to(0.1, 1.0, 0.25),
                    [-0.7, -0.45, -0.3, -0.2],
                );
            }
        }
        Gesture::Think => {
            aim.head = [3.0, -5.0, 8.0];
            aim.back = [0.0, 0.0, -2.0];
            aim.arms[0] = fit.waist;
            aim.arms[1] = Arm {
                level: 1.0,
                curl: [0.25, 0.5, 0.65, 0.75],
                ..Arm::default()
            };
        }
        Gesture::Point => {
            aim.head = [0.0, -5.0, 5.0];
            aim.back = [0.0, 3.0, -1.5];
            aim.arms[1] = arm(
                right(0.26, -0.8, 0.54),
                right(0.5, 0.2, 0.84),
                right(0.6, 0.08, 0.8),
                right(-0.75, 0.65, 0.0),
                [-0.9, -0.75, -0.55, -0.35],
            );
        }
        Gesture::Bow => {
            // The hands come together first.
            aim.bow = if since > 0.35 { BOW } else { 0.0 };
            aim.head = [if since > 0.35 { 10.0 } else { 2.0 }, 0.0, 0.0];
            aim.arms = fit.clasped;
        }
        Gesture::ArmsCrossed => {
            aim.back = [-1.0, 0.0, -2.5];
            aim.head = [2.0, -3.0, 7.0];
            aim.arms = fit.folded[Style::Female as usize];
        }
    }
    aim
}
