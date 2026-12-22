use std::path::Path;

use crate::api::Size;
use crate::error::ImageError;
use crate::store::Store;
use crate::store_types::{Conversation, Turn, TurnKind, TurnResult, TurnStatus, next_turn_id};

fn add_turn(c: &mut Conversation, status: TurnStatus) -> String {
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
        result: None,
        made_with: None,
        memory: Vec::new(),
        sent: None,
        copy: None,
    });
    id
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("images"));
    (dir, store)
}

fn never(_: &str) -> bool {
    false
}

#[test]
fn store_create_open_round_trip() {
    let (_d, s) = store();
    let c = s.create("A wooden   shop sign").unwrap();
    assert_eq!(c.title, "A wooden shop sign");
    let back = s.open(&c.id, &never, false).unwrap();
    assert_eq!(back, c);
}

#[test]
fn store_two_stores_add_turns_without_loss() {
    let (_d, s1) = store();
    let s2 = s1.clone();
    let c = s1.create("x").unwrap();
    let id = c.id.clone();
    let run = |s: Store, id: String| {
        std::thread::spawn(move || {
            for _ in 0..20 {
                s.update(&id, |c| {
                    add_turn(c, TurnStatus::Running);
                    Ok(())
                })
                .unwrap();
            }
        })
    };
    let a = run(s1.clone(), id.clone());
    let b = run(s2, id.clone());
    a.join().unwrap();
    b.join().unwrap();
    let back = s1.open(&id, &|_| true, false).unwrap();
    assert_eq!(back.turns.len(), 40);
    assert_eq!(back.revision, 41);
    let mut ids: Vec<_> = back.turns.iter().map(|t| t.id.clone()).collect();
    ids.dedup();
    assert_eq!(ids.len(), 40);
}

#[test]
fn store_picture_never_overwritten() {
    let (_d, s) = store();
    let c = s.create("x").unwrap();
    let (file, sha) = s.save_picture(&c.id, "t0001", b"one").unwrap();
    assert_eq!(file, "pictures/t0001.png");
    assert_eq!(sha.len(), 64);
    let err = s.save_picture(&c.id, "t0001", b"two").unwrap_err();
    assert!(matches!(err, ImageError::Store(m) if m == "picture already exists"));
    let path = s.picture_path(&c.id, &file).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"one");
}

#[test]
fn store_attachment_identical_and_never_overwritten() {
    let (d, s) = store();
    let c = s.create("x").unwrap();
    let src = d.path().join("logo.JPG");
    let bytes: Vec<u8> = (0..=255).collect();
    std::fs::write(&src, &bytes).unwrap();
    let (file, name) = s.save_attachment(&c.id, "t0002", 1, &src).unwrap();
    assert_eq!(file, "attached/t0002-1.jpg");
    assert_eq!(name, "logo.JPG");
    assert_eq!(
        std::fs::read(s.picture_path(&c.id, &file).unwrap()).unwrap(),
        bytes
    );
    assert!(s.save_attachment(&c.id, "t0002", 1, &src).is_err());
    assert_eq!(std::fs::read(&src).unwrap(), bytes);
}

fn write_raw(s: &Store, name: &str, text: &str) -> std::path::PathBuf {
    let dir = s.conversations_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("conversation.json");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn store_damaged_json_skipped_and_untouched() {
    let (_d, s) = store();
    let good = s.create("good").unwrap();
    let path = write_raw(&s, "20200101-000000-aaaaaa", "{ not json");
    let list = s.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, good.id);
    assert_eq!(std::fs::read(&path).unwrap(), b"{ not json");
}

#[test]
fn store_newer_version_refused_and_untouched() {
    let (_d, s) = store();
    let c = s.create("x").unwrap();
    let path = s.conversations_dir().join(&c.id).join("conversation.json");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\"format_version\": 1", "\"format_version\": 99");
    std::fs::write(&path, &text).unwrap();
    let err = s.open(&c.id, &never, false).unwrap_err();
    assert!(err.to_string().contains("newer SlimLLM"));
    assert!(s.update(&c.id, |_| Ok(())).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn store_running_turn_failed_or_kept() {
    let (_d, s) = store();
    let c = s.create("x").unwrap();
    let t = s
        .update(&c.id, |c| Ok(add_turn(c, TurnStatus::Running)))
        .unwrap();
    let failed = s.open(&c.id, &never, false).unwrap();
    assert_eq!(failed.turns[0].status, TurnStatus::Failed);
    assert_eq!(
        failed.turns[0].error.as_deref(),
        Some("SlimLLM was closed while this picture was being made.")
    );
    let here = s.open(&c.id, &|x| x == t, false).unwrap();
    assert_eq!(here.turns[0].status, TurnStatus::Running);
    let leased = s.open(&c.id, &never, true).unwrap();
    assert_eq!(leased.turns[0].status, TurnStatus::Running);
    // The file itself still says running.
    let disk = s.update(&c.id, |c| Ok(c.turns[0].status)).unwrap();
    assert_eq!(disk, TurnStatus::Running);
}

#[test]
fn store_done_turn_never_changed() {
    let (_d, s) = store();
    let c = s.create("x").unwrap();
    let t = s
        .update(&c.id, |c| Ok(add_turn(c, TurnStatus::Running)))
        .unwrap();
    let result = TurnResult {
        file: "pictures/t0001.png".into(),
        width: 8,
        height: 8,
        sha256: "ab".into(),
    };
    s.update(&c.id, |c| {
        c.finish_turn(&t, TurnStatus::Done, None, Some(result.clone()), None)
    })
    .unwrap();
    let err = s.update(&c.id, |c| c.turn_mut(&t).map(|_| ())).unwrap_err();
    assert!(err.to_string().contains("already finished"));
    assert!(
        s.update(&c.id, |c| {
            c.finish_turn(&t, TurnStatus::Failed, None, None, None)
        })
        .is_err()
    );
}

#[test]
fn store_list_newest_first_with_pictures() {
    let (_d, s) = store();
    let old = write_raw(&s, "20200101-000000-aaaaaa", "");
    let c = Conversation {
        removed_up_to: 0,
        format_version: 1,
        revision: 1,
        id: "20200101-000000-aaaaaa".into(),
        title: "older".into(),
        created: "2020-01-01T00:00:00Z".into(),
        updated: "2020-01-01T00:00:00Z".into(),
        turns: vec![],
    };
    std::fs::write(&old, serde_json::to_string(&c).unwrap()).unwrap();
    let newer = s.create("newer").unwrap();
    let t = s
        .update(&newer.id, |c| Ok(add_turn(c, TurnStatus::Running)))
        .unwrap();
    s.update(&newer.id, |c| {
        c.finish_turn(
            &t,
            TurnStatus::Done,
            None,
            Some(TurnResult {
                file: "pictures/t0001.png".into(),
                width: 8,
                height: 8,
                sha256: "ab".into(),
            }),
            None,
        )
    })
    .unwrap();
    let list = s.list();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, newer.id);
    assert_eq!(list[0].pictures, 1);
    assert!(
        list[0]
            .newest_picture
            .as_deref()
            .is_some_and(Path::is_absolute)
    );
    assert_eq!(list[1].title, "older");
    assert_eq!(list[1].newest_picture, None);
}

#[test]
fn store_update_starts_over_when_another_program_wrote() {
    let (_d, s) = store();
    let c = s.create("x").unwrap();
    let path = s.conversations_dir().join(&c.id).join("conversation.json");
    let mut runs = 0;
    s.update(&c.id, |mine| {
        runs += 1;
        if runs == 1 {
            let mut other = mine.clone();
            other.revision += 1;
            add_turn(&mut other, TurnStatus::Running);
            std::fs::write(&path, serde_json::to_string(&other).unwrap()).unwrap();
        }
        add_turn(mine, TurnStatus::Running);
        Ok(())
    })
    .unwrap();
    assert_eq!(runs, 2);
    let back = s.open(&c.id, &|_| true, false).unwrap();
    let ids: Vec<_> = back.turns.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["t0001", "t0002"]);
    assert_eq!(back.revision, 3);
}
