//! Hands at their places, outside of the body, and motions without a jolt, on the real files.

use std::collections::BTreeSet;

use glam::Vec3;

use crate::guard::{ARMS, Skin};
use crate::shell::Shell;
use crate::tests::{each, real_files};
use crate::{Idle, Pose, load, ready_worn};

const FRAME: f32 = 1.0 / 60.0;
const HELD: [&str; 14] = [
    "alluring",
    "blow-kiss",
    "cute",
    "facepalm",
    "fan-mode",
    "hair-twirl",
    "hands-over-face",
    "heart-hands",
    "hungry",
    "innocent",
    "mock-apology",
    "outraged",
    "prayer",
    "thumbs-down",
];

/// How far a hand may be in, more than where its places are; the first is for a quick arrival,
/// which the soft push out follows a moment later.
const DEEP: [f32; 2] = [0.04, 0.015];
/// Metres per second that a wrist may be faster or slower from one frame to the next.
const JOLT: f32 = 1.3;

#[test]
fn hands_stay_out_of_the_body_at_every_moment_and_nothing_jolts() {
    let hidden = BTreeSet::new();
    each(real_files(), |path| {
        let model = load(&path).expect("reads");
        let rest = Pose::rest(&model);
        let Some(shell) = Shell::new(&model, &rest, &hidden) else {
            return;
        };
        let arms = ARMS.map(|names| Skin::find(&model, &rest, names));
        let [Some(left), Some(right)] = arms else {
            return;
        };
        for name in HELD {
            let mut idle = Idle::new(Pose::rest(&model), 1);
            let eye = Vec3::new(0.0, 1.5, 5.0);
            for _ in 0..30 {
                idle.step(&model, FRAME, eye);
            }
            let clip = ready_worn(&model, name, &hidden).expect("plays");
            let sunk = clip.sunk;
            idle.drive.play(&model, clip);
            let arms = [&left, &right];
            let mut was: Option<[Vec3; 2]> = None;
            let mut fast = [Vec3::ZERO; 2];
            for frame in 0..480 {
                let pose = idle.step(&model, FRAME, eye).0;
                let now = arms.map(|arm| pose.position(arm.nodes[2]));
                let seconds = frame as f32 * FRAME;
                for at in 0..2 {
                    let speed = was.map_or(Vec3::ZERO, |was| (now[at] - was[at]) / FRAME);
                    let jolt = speed.distance(fast[at]);
                    let what = format!("{} {name} at {seconds}", path.display());
                    assert!(jolt < JOLT, "{what}: a jolt of {jolt}");
                    fast[at] = speed;
                    // Just before, it still hangs at the side.
                    if idle.drive.acts() && (0.35..2.0).contains(&seconds) {
                        let deep = arms[at].sunk(&shell, &pose)[0] - sunk[at][0].max(0.0);
                        assert!(
                            deep < DEEP[usize::from(seconds > 0.9)],
                            "{what}: {deep} in the body"
                        );
                    }
                }
                was = Some(now);
            }
        }
    });
}
