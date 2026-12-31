use std::path::Path;
use std::time::Duration;

use eframe::egui;
use serde_json::{Value, json};
use slimllm_core::window::{AvatarOrder, AvatarReply, MotionOrder, avatar_reply_file};

use super::AvatarView;
use crate::avatar_state::source;

/// Kyle comes with the source, so these run everywhere.
fn kyle() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/avatar/kyle/kyle.vrm")
}

fn told(view: &mut AvatarView, dir: &Path, order: AvatarOrder) -> AvatarReply {
    let ctx = egui::Context::default();
    let wanted = source(kyle());
    std::fs::create_dir_all(avatar_reply_file(dir, 1).parent().unwrap()).unwrap();
    view.order(dir, 1, order);
    for _ in 0..12_000 {
        view.obey(&ctx, Some(&wanted));
        if let Ok(bytes) = std::fs::read(avatar_reply_file(dir, 1)) {
            std::fs::remove_file(avatar_reply_file(dir, 1)).unwrap();
            return serde_json::from_slice(&bytes).unwrap();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no answer");
}

fn list(what: &str) -> AvatarOrder {
    AvatarOrder::List { what: what.into() }
}

fn pose(step: Value) -> AvatarOrder {
    AvatarOrder::Pose {
        step: Some(step),
        hold: None,
        release: Vec::new(),
    }
}

#[test]
fn orders_are_carried_out_answered_and_refused_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut view = AvatarView::default();
    let all = told(&mut view, dir, list("summary"));
    assert_eq!(all.error, None);
    assert!(
        all.data["motions"]["ready_made"]
            .to_string()
            .contains("sit")
    );
    assert!(
        told(&mut view, dir, list("hats"))
            .error
            .unwrap()
            .contains("materials")
    );

    let nod = json!({ "bones": { "head": [20, 0, 0] }, "faces": { "happy": 1 } });
    let done = told(&mut view, dir, pose(nod.clone()));
    assert_eq!((done.error, done.seconds), (None, 0.5));
    let now = &told(&mut view, dir, list("summary")).data["now"];
    assert_eq!(now["held_bones"], json!(["head"]));
    assert_eq!(now["held_faces"], json!(["happy"]));
    let wrong = told(
        &mut view,
        dir,
        pose(json!({ "bones": { "tail": [0, 0, 0] } })),
    );
    assert!(wrong.error.unwrap().contains("no bone named 'tail'"));
    let let_go = AvatarOrder::Pose {
        step: None,
        hold: None,
        release: vec!["all".into()],
    };
    assert_eq!(told(&mut view, dir, let_go).text, "Let go.");

    view.paused = true;
    assert!(
        told(&mut view, dir, pose(nod))
            .error
            .unwrap()
            .contains("paused")
    );
}

#[test]
fn a_motion_is_kept_played_by_name_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut view = AvatarView::default();
    let steps = vec![json!({ "bones": { "head": [0, 30, 0] } })];
    let mut motion = |order: MotionOrder| told(&mut view, dir, AvatarOrder::Motion(order));
    let keep = MotionOrder {
        steps,
        save_as: Some("look left".into()),
        ..MotionOrder::default()
    };
    assert_eq!(motion(keep.clone()).data["kept"], json!(["look left"]));
    assert!(motion(keep).error.unwrap().contains("replace"));
    let play = |name: &str| MotionOrder {
        play: Some(name.into()),
        ..MotionOrder::default()
    };
    for name in ["look left", "dance", "wave"] {
        assert_eq!(motion(play(name)).error, None, "{name}");
    }
    assert!(motion(play("fly")).error.unwrap().contains("look left"));
    let delete = MotionOrder {
        delete: Some("look left".into()),
        ..MotionOrder::default()
    };
    assert_eq!(motion(delete).data["kept"], json!([]));
    assert!(motion(MotionOrder::default()).error.is_some());
}

#[test]
fn a_look_with_one_wrong_name_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut view = AvatarView::default();
    let mut look = |value: Value| told(&mut view, dir, AvatarOrder::Look(value));
    let good = look(json!({
        "hide": ["hair"], "eyes": [0.5, 0.0], "switches": { "blinking": false },
        "light": { "turn": 90, "tilt": 10, "color": "#ff0000", "strength": 1 },
    }));
    assert_eq!(good.error, None);
    assert_eq!(good.data["hidden_parts"], 1);
    assert_eq!(good.data["switches"]["blinking"], false);
    assert_eq!(good.data["light_color"], "#ff0000");
    let wrong = look(json!({ "show": ["hair"], "switches": { "flying": true } }));
    assert!(wrong.error.unwrap().contains("lip-sync"));
    let now = look(json!({}));
    assert_eq!(now.data["hidden_parts"], 1, "nothing was changed");
    let plain = look(json!({ "reset": true }));
    assert_eq!(plain.data["hidden_parts"], 0);
    assert_eq!(plain.data["eyes"], Value::Null);
    assert_eq!(plain.data["switches"]["blinking"], true);
}
