//! Every mood on every character: it loads, can be seen, and leaves the mouth to talking.

use glam::Vec3;

use crate::tests::{each, real_files};
use crate::{BLUSH, FEELINGS, Idle, Pose, Style, add_blush, face_weights, load, ready, redness};

const FRAME: f32 = 1.0 / 30.0;

#[test]
fn every_mood_can_be_seen_on_every_character() {
    let mut files = real_files();
    files.extend(std::env::var_os("SLIMLLM_TEST_RIBS").map(Into::into));
    each(files, |file| {
        let mut model = load(&file).expect("loads");
        let reds = add_blush(&mut model);
        for style in [Style::Male, Style::Female] {
            assert!(
                Pose::standing(&model, style)
                    .world
                    .iter()
                    .all(|m| m.is_finite())
            );
        }
        // Red cheeks lie on a small part of the character, and are fully red somewhere.
        if !reds.is_empty() {
            let points = reds.iter().flatten();
            let red = points.clone().filter(|red| red[0] > 0.02).count();
            let most = points.map(|red| red[0]).fold(0.0, f32::max);
            assert!(red > 0 && most > 0.7, "{}: {red} {most}", file.display());
            assert!(BLUSH.iter().all(|name| model.face(name).is_some()));
        }
        let idle = Idle::new(Pose::relaxed(&model), 1);
        let at = |idle: &mut Idle, seconds: f32| {
            let steps = (seconds / FRAME) as usize;
            let all = (0..steps).map(|_| idle.step(&model, FRAME, Vec3::new(0.0, 1.5, 3.0)));
            all.last().expect("a step")
        };
        let plain = at(&mut idle.clone(), 1.0).0;
        let seen = |name: &str| {
            let clip = ready(&model, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(clip.gives_way, "{name}");
            let mut idle = idle.clone();
            idle.drive.play(&model, clip);
            let (pose, faces) = at(&mut idle, 1.0);
            let turned = |node: &usize| {
                let turn = |pose: &Pose| pose.world[*node].to_scale_rotation_translation().1;
                turn(&pose).angle_between(turn(&plain))
            };
            let turned = model.bones.values().map(turned).fold(0.0, f32::max);
            let weights = face_weights(&model, &faces);
            let face = weights.iter().flatten().any(|weight| *weight > 0.1);
            let seen = turned > 0.02 || face || redness(&faces)[0] > 0.1;
            assert!(seen, "{}: {name}", file.display());
        };
        // Nothing of one mood is left for the next, so they can be tried side by side.
        std::thread::scope(|scope| {
            for some in FEELINGS.chunks(FEELINGS.len().div_ceil(4)) {
                let seen = &seen;
                scope.spawn(move || some.iter().copied().for_each(seen));
            }
        });
    });
}

#[test]
fn a_mood_leaves_the_mouth_to_talking_and_keeps_part_of_a_smile() {
    let Some(file) = std::env::var_os("SLIMLLM_TEST_RIBS") else {
        return;
    };
    let model = load(file.as_ref()).expect("loads");
    let mut idle = Idle::new(Pose::relaxed(&model), 1);
    idle.drive
        .play(&model, ready(&model, "excited").expect("a mood"));
    let shown = |idle: &mut Idle, name: &str| {
        let mut faces = Vec::new();
        for _ in 0..20 {
            faces = idle.step(&model, FRAME, Vec3::new(0.0, 1.5, 3.0)).1;
        }
        faces
            .iter()
            .filter(|f| f.0.eq_ignore_ascii_case(name))
            .map(|f| f.1)
            .sum::<f32>()
    };
    assert!(shown(&mut idle, "jawOpen") > 0.15);
    idle.talk(true);
    assert!(shown(&mut idle, "jawOpen") < 0.01);
    assert!(shown(&mut idle, "mouthSmileLeft") > 0.3);
}
