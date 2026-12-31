//! Folded arms, on every character, in both ways.

use glam::Vec3;

use crate::pose::Pose;
use crate::tests::{each, real_files};
use crate::tests_gesture::deepest_of;
use crate::{Gesture, Idle, Style};

/// How far a place is from the line between two others.
fn from_line(place: Vec3, [a, b]: [Vec3; 2]) -> f32 {
    let part = (place - a).dot(b - a) / (b - a).length_squared();
    place.distance(a.lerp(b, part.clamp(0.0, 1.0)))
}

#[test]
fn folded_arms_lie_on_the_body_and_on_each_other() {
    each(real_files(), |file| {
        let model = crate::load(&file).unwrap();
        let mut elbows = Vec::new();
        for style in [Style::Male, Style::Female] {
            let what = format!("{}: {style:?}", model.info.title);
            let mut idle = Idle::new(Pose::relaxed(&model), 5);
            idle.prepare(&model);
            idle.play(Gesture::ArmsCrossed, style);
            let mut pose = Pose::relaxed(&model);
            for _ in 0..60 {
                pose = idle.step(&model, 1.0 / 30.0, Vec3::new(0.0, 1.4, 4.0)).0;
            }
            let arm = |side: &str| {
                ["UpperArm", "LowerArm", "Hand", "MiddleProximal"]
                    .map(|bone| pose.position(model.bones[&format!("{side}{bone}")]))
            };
            let (left, right) = (arm("left"), arm("right"));
            let long = left[1].distance(left[2]);
            for [_, elbow, wrist, _] in [left, right] {
                let rise = ((wrist.y - elbow.y) / long).asin().to_degrees();
                assert!((-10.0..32.0).contains(&rise), "{what}: rises {rise}");
            }
            // The left hand is on the right upper arm, the right one behind the left upper arm.
            let on = from_line(left[3], [right[0], right[1]]);
            assert!(on < 0.6 * long, "{what}: the left hand is {on} away");
            assert!(left[3].z > right[0].lerp(right[1], 0.6).z, "{what}");
            let tucked = from_line(right[3], [left[0], left[1]]);
            assert!(tucked < 0.55 * long, "{what}: the right hand, {tucked}");
            // Where they cross, seen from the front, they touch.
            let parts = || (0..=40).map(|part| part as f32 / 40.0);
            let pairs = parts().flat_map(|a| parts().map(move |b| (a, b)));
            let pairs = pairs.map(|(a, b)| left[1].lerp(left[2], a) - right[1].lerp(right[2], b));
            let nearest =
                pairs.min_by(|a, b| a.truncate().length().total_cmp(&b.truncate().length()));
            let by = nearest.unwrap();
            assert!(by.length() < 0.6 * long, "{what}: not on each other, {by}");
            // The tucked hand cannot be seen.
            let seen = |joint: &str| joint.contains("forearm") || joint.starts_with("left");
            let (deep, joint) = deepest_of(&model, &pose, seen);
            assert!(deep < 0.04, "{what}: {joint} is {deep} in the body");
            elbows.push(left[1].x - right[1].x);
        }
        assert!(elbows[0] > elbows[1] - 0.005, "wider for a man: {elbows:?}");
    });
}
