//! Tests for `slimllm image`: parsing, argument checks and store output, with no engine.

use std::path::Path;

use clap::Parser as _;
use slimllm_core::paths::AppPaths;
use slimllm_image::Size;
use slimllm_image::fakes::{FakeEngine, fake_images};
use slimllm_image::store::Store;
use slimllm_image::store_types::{Turn, TurnKind, TurnResult, TurnStatus};

use super::*;

#[derive(Debug, clap::Parser)]
struct Wrap {
    #[command(subcommand)]
    command: ImageCommand,
}

fn parse(args: &[&str]) -> Result<ImageCommand, clap::Error> {
    Wrap::try_parse_from(std::iter::once("image").chain(args.iter().copied())).map(|w| w.command)
}

fn temp_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::new(dir.path().join("images"));
    (dir, store)
}

/// Sets the `updated` stamp directly, so the newest-first order does not depend on the clock.
fn set_updated(store: &Store, id: &str, stamp: &str) {
    let path = store.conversations_dir().join(id).join("conversation.json");
    let text = std::fs::read_to_string(&path).expect("read conversation");
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
    value["updated"] = serde_json::Value::String(stamp.to_string());
    std::fs::write(&path, value.to_string()).expect("write conversation");
}

/// Adds a finished turn whose picture file is a small placeholder (export copies the bytes).
fn add_done_turn(store: &Store, id: &str) {
    let folder = store.conversations_dir().join(id).join("pictures");
    std::fs::create_dir_all(&folder).expect("pictures folder");
    std::fs::write(folder.join("t0001.png"), b"fake png bytes").expect("picture");
    store
        .update(id, |c| {
            c.turns.push(Turn {
                id: "t0001".into(),
                kind: TurnKind::Create,
                prompt: "a cat".into(),
                created: "2026-01-01T00:00:00Z".into(),
                inputs: Vec::new(),
                size: Size {
                    width: 64,
                    height: 64,
                },
                status: TurnStatus::Done,
                error: None,
                result: Some(TurnResult {
                    file: "pictures/t0001.png".into(),
                    width: 64,
                    height: 64,
                    // Of `b"fake png bytes"`, so that a copy can be confirmed.
                    sha256: "86610c40efe63f0a46c58c4b605c164b4ffa3a3ad3f1dcf13e6ba4c59cb3ce16"
                        .into(),
                }),
                made_with: None,
                memory: Vec::new(),
                sent: None,
                copy: None,
            });
            Ok(())
        })
        .expect("add turn");
}

#[test]
fn create_takes_a_prompt_and_a_size() {
    let cmd = parse(&["create", "a red fox", "--size", "512x768"]).expect("parse");
    match cmd {
        ImageCommand::Create { prompt, size } => {
            assert_eq!(prompt, "a red fox");
            assert_eq!(
                size,
                Some(Size {
                    width: 512,
                    height: 768
                })
            );
        }
        other => panic!("wrong command: {other:?}"),
    }
}

#[test]
fn create_rejects_a_bad_size() {
    assert!(parse(&["create", "x", "--size", "512by768"]).is_err());
}

#[test]
fn edit_takes_conversation_turn_and_pictures() {
    let cmd = parse(&[
        "edit",
        "more blue",
        "--conversation",
        "c1",
        "--turn",
        "t0002",
        "--picture",
        "a.png",
        "--picture",
        "b.png",
    ])
    .expect("parse");
    match cmd {
        ImageCommand::Edit {
            prompt,
            conversation,
            turn,
            pictures,
        } => {
            assert_eq!(prompt, "more blue");
            assert_eq!(conversation.as_deref(), Some("c1"));
            assert_eq!(turn.as_deref(), Some("t0002"));
            assert_eq!(
                pictures,
                vec![PathBuf::from("a.png"), PathBuf::from("b.png")]
            );
        }
        other => panic!("wrong command: {other:?}"),
    }
}

#[test]
fn more_than_three_pictures_are_refused() {
    let cmd = parse(&[
        "edit",
        "x",
        "--picture",
        "1.png",
        "--picture",
        "2.png",
        "--picture",
        "3.png",
        "--picture",
        "4.png",
    ])
    .expect("parse");
    let ImageCommand::Edit { pictures, .. } = cmd else {
        panic!("not an edit");
    };
    assert!(check_pictures(pictures.len()).is_err());
    assert!(check_pictures(3).is_ok());
}

#[test]
fn retry_takes_conversation_and_turn() {
    let cmd = parse(&["retry", "c1", "t0003"]).expect("parse");
    assert!(matches!(
        cmd,
        ImageCommand::Retry { ref conversation, ref turn } if conversation == "c1" && turn == "t0003"
    ));
}

#[test]
fn delete_without_yes_is_refused() {
    let without = parse(&["delete", "c1"]).expect("parse");
    let ImageCommand::Delete { yes, .. } = without else {
        panic!("not a delete");
    };
    assert!(check_delete(yes).is_err());

    let with = parse(&["delete", "c1", "--yes"]).expect("parse");
    let ImageCommand::Delete { yes, .. } = with else {
        panic!("not a delete");
    };
    assert!(check_delete(yes).is_ok());
}

#[test]
fn export_and_release_options_parse() {
    let export =
        parse(&["export", "c1", "out.webp", "--turn", "t0002", "--overwrite"]).expect("parse");
    assert!(matches!(
        export,
        ImageCommand::Export { overwrite: true, ref turn, .. } if turn.as_deref() == Some("t0002")
    ));
    let release = parse(&["release", "--force"]).expect("parse");
    assert!(matches!(release, ImageCommand::Release { force: true }));
    assert!(matches!(parse(&["status"]), Ok(ImageCommand::Status)));
    assert!(matches!(parse(&["list"]), Ok(ImageCommand::List)));
    assert!(matches!(
        parse(&["show", "c1"]),
        Ok(ImageCommand::Show { .. })
    ));
    assert!(matches!(
        parse(&["rename", "c1", "New name"]),
        Ok(ImageCommand::Rename { .. })
    ));
}

#[test]
fn list_prints_both_conversations_newest_first() {
    let (_dir, store) = temp_store();
    let older = store.create("first picture").expect("create").id;
    let newer = store.create("second picture").expect("create").id;
    set_updated(&store, &older, "2026-01-01T10:00:00Z");
    set_updated(&store, &newer, "2026-02-01T10:00:00Z");

    let text = list_text(&store);
    let at_newer = text.find(&newer).expect("newer listed");
    let at_older = text.find(&older).expect("older listed");
    assert!(at_newer < at_older, "newest first:\n{text}");
    assert!(text.contains("second picture"));
    assert!(text.contains("first picture"));
}

#[test]
fn list_of_an_empty_store_says_so() {
    let (_dir, store) = temp_store();
    assert_eq!(list_text(&store), "No saved picture conversations.\n");
}

#[test]
fn export_refuses_an_existing_file_without_overwrite() {
    let (dir, store) = temp_store();
    let id = store.create("a cat").expect("create").id;
    add_done_turn(&store, &id);
    let target: &Path = &dir.path().join("out.png");
    std::fs::write(target, b"old").expect("existing file");

    let refused = store.export(&id, None, target, false);
    assert!(refused.is_err(), "an existing file must not be replaced");
    assert_eq!(std::fs::read(target).expect("still there"), b"old");

    let replaced = store.export(&id, None, target, true);
    assert!(replaced.is_ok(), "--overwrite replaces the file");
}

#[test]
fn show_lists_each_turn_with_its_status() {
    let (_dir, store) = temp_store();
    let conversation = store.create("a cat").expect("create");
    add_done_turn(&store, &conversation.id);
    let found = store
        .open(&conversation.id, &|_| false, true)
        .expect("open");
    let text = show_text(&store, &found);
    assert!(text.contains("t0001"));
    assert!(text.contains("done"));
    assert!(text.contains("a cat"));
}

#[tokio::test]
async fn delete_copies_first_and_is_refused_without_an_output_folder() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_roots(tmp.path().join("config"), tmp.path().join("data"), None);
    let images = fake_images(&tokio::runtime::Handle::current(), paths, FakeEngine::new());
    let store = images.store();
    let id = store.create("a cat").expect("create").id;
    add_done_turn(store, &id);

    let refused = delete(&images, &id).expect_err("no Output folder");
    assert_eq!(
        refused.to_string(),
        "Pick an Output folder first (the Folder button on the Images screen), \
         so your pictures are kept."
    );
    assert_eq!(store.list().len(), 1);

    let folder = tmp.path().join("kept");
    store.set_output(&folder).expect("set folder");
    delete(&images, &id).expect("delete");
    assert!(store.list().is_empty());
    let kept: Vec<_> = std::fs::read_dir(&folder)
        .expect("folder")
        .map(|entry| std::fs::read(entry.expect("entry").path()).expect("read"))
        .collect();
    assert_eq!(kept, [b"fake png bytes".to_vec()]);
    images.shutdown().await;
}
