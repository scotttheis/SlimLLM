use std::path::PathBuf;

use crate::api::Size;
use crate::store::Store;
use crate::store_types::{Conversation, Turn, TurnKind, TurnResult, TurnStatus, next_turn_id};

fn alpha_png() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/alpha.png");
    std::fs::read(path).unwrap()
}

fn add_turn(c: &mut Conversation, status: TurnStatus, result: Option<TurnResult>) -> String {
    let id = next_turn_id(c);
    c.turns.push(Turn {
        id: id.clone(),
        kind: TurnKind::Create,
        prompt: "p".into(),
        created: "2026-12-10T18:45:00Z".into(),
        inputs: vec![],
        size: Size {
            width: 8,
            height: 8,
        },
        status,
        error: None,
        result,
        made_with: None,
        memory: Vec::new(),
        sent: None,
        copy: None,
    });
    id
}

/// A store with one finished turn holding `alpha.png`.
fn setup() -> (tempfile::TempDir, Store, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::new(dir.path().join("images"));
    let c = s.create("sign").unwrap();
    let png = alpha_png();
    let turn = s
        .update(&c.id, |c| Ok(add_turn(c, TurnStatus::Running, None)))
        .unwrap();
    let (file, sha256) = s.save_picture(&c.id, &turn, &png).unwrap();
    s.update(&c.id, |c| {
        c.finish_turn(
            &turn,
            TurnStatus::Done,
            None,
            Some(TurnResult {
                file: file.clone(),
                width: 8,
                height: 8,
                sha256: sha256.clone(),
            }),
            None,
        )
    })
    .unwrap();
    (dir, s, c.id, turn)
}

fn out(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    dir.path().join(name)
}

#[test]
fn store_export_png_is_byte_identical() {
    let (d, s, id, _) = setup();
    let t = out(&d, "a.png");
    let n = s.export(&id, None, &t, false).unwrap();
    assert_eq!(std::fs::read(&t).unwrap(), alpha_png());
    assert_eq!(n, alpha_png().len() as u64);
    assert!(!out(&d, "a.png.tmp").exists());
}

#[test]
fn store_export_jpg_flattens_on_white() {
    let (d, s, id, turn) = setup();
    let src = image::load_from_memory(&alpha_png()).unwrap().to_rgba8();
    let t = out(&d, "a.JPG");
    s.export(&id, Some(&turn), &t, false).unwrap();
    let jpg = image::open(&t).unwrap().to_rgb8();
    assert_eq!(jpg.dimensions(), src.dimensions());
    let mut seen = false;
    for (x, y, p) in src.enumerate_pixels() {
        if p.0[3] == 0 {
            seen = true;
            for c in jpg.get_pixel(x, y).0 {
                assert!(c >= 250, "pixel {x},{y} not white: {c}");
            }
        }
    }
    assert!(seen, "fixture has no transparent pixel");
}

#[test]
fn store_export_webp_is_lossless() {
    let (d, s, id, _) = setup();
    let src = image::load_from_memory(&alpha_png()).unwrap().to_rgba8();
    let t = out(&d, "a.webp");
    s.export(&id, None, &t, false).unwrap();
    assert_eq!(image::open(&t).unwrap().to_rgba8(), src);
}

#[test]
fn store_export_existing_refused_then_overwrite() {
    let (d, s, id, _) = setup();
    let t = out(&d, "a.png");
    std::fs::write(&t, b"mine").unwrap();
    let e = s.export(&id, None, &t, false).unwrap_err();
    assert_eq!(e.to_string(), "That file already exists.");
    assert_eq!(std::fs::read(&t).unwrap(), b"mine");
    s.export(&id, None, &t, true).unwrap();
    assert_eq!(std::fs::read(&t).unwrap(), alpha_png());
}

#[test]
fn store_export_bad_extension_and_missing_folder() {
    let (d, s, id, _) = setup();
    let e = s.export(&id, None, &out(&d, "a.gif"), false).unwrap_err();
    assert_eq!(e.to_string(), "Use .png, .jpg or .webp.");
    let t = d.path().join("nope").join("a.png");
    assert!(s.export(&id, None, &t, false).is_err());
    assert!(!d.path().join("nope").exists());
}

#[test]
fn store_export_turn_not_done_is_error() {
    let (d, s, id, _) = setup();
    let running = s
        .update(&id, |c| Ok(add_turn(c, TurnStatus::Running, None)))
        .unwrap();
    let t = out(&d, "a.png");
    assert!(s.export(&id, Some(&running), &t, false).is_err());
    assert!(s.export(&id, Some("t9999"), &t, false).is_err());
    assert!(!t.exists());
}

#[test]
fn store_export_nothing_done_is_error() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::new(dir.path().join("images"));
    let c = s.create("x").unwrap();
    assert!(s.export(&c.id, None, &out(&dir, "a.png"), false).is_err());
}

#[test]
fn store_export_rename() {
    let (_d, s, id, _) = setup();
    s.rename(&id, "  New name ").unwrap();
    assert_eq!(s.open(&id, &|_| false, true).unwrap().title, "New name");
    let e = s.rename(&id, "   ").unwrap_err();
    assert_eq!(e.to_string(), "The title cannot be empty.");
}

#[test]
fn store_export_delete_removes_folder() {
    let (_d, s, id, _) = setup();
    let folder = s.folder(&id).unwrap();
    let e = s.delete(&id, true).unwrap_err();
    assert_eq!(
        e.to_string(),
        "A picture is being made in this conversation."
    );
    assert!(folder.exists());
    s.delete(&id, false).unwrap();
    assert!(!folder.exists());
    assert!(s.delete(&id, false).is_err());
}

#[test]
fn store_export_keeps_the_stored_pictures_and_a_foreign_tmp_file() {
    let (d, s, id, turn) = setup();
    let stored = s
        .picture_path(&id, &format!("pictures/{turn}.png"))
        .unwrap();
    let e = s.export(&id, None, &stored, true).unwrap_err();
    assert!(e.to_string().contains("outside"), "{e}");
    assert_eq!(std::fs::read(&stored).unwrap(), alpha_png());
    let foreign = out(&d, "a.png.tmp");
    std::fs::write(&foreign, b"mine").unwrap();
    s.export(&id, None, &out(&d, "a.png"), false).unwrap();
    assert_eq!(std::fs::read(&foreign).unwrap(), b"mine");
}
