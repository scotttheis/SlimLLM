use std::path::{Path, PathBuf};

use crate::api::Size;
use crate::error::ImageError;
use crate::fakes::FakeEngine;
use crate::ops::Images;
use crate::ops_tests::{Setup, idle, send, setup, slow};
use crate::ops_types::{Cleared, Started, State};
use crate::store::Store;
use crate::store_types::{Turn, TurnKind, TurnResult, TurnStatus};

/// A finished picture put straight on disk.
fn finished(store: &Store, prompt: &str) -> String {
    let id = store.create(prompt).unwrap().id;
    let (file, sha256) = store.save_picture(&id, "t0001", b"picture bytes").unwrap();
    store
        .update(&id, |c| {
            c.turns.push(Turn {
                id: "t0001".into(),
                kind: TurnKind::Create,
                prompt: prompt.into(),
                created: "2026-12-12T14:03:22Z".into(),
                inputs: Vec::new(),
                size: Size {
                    width: 64,
                    height: 64,
                },
                status: TurnStatus::Done,
                error: None,
                result: Some(TurnResult {
                    file: file.clone(),
                    width: 64,
                    height: 64,
                    sha256: sha256.clone(),
                }),
                made_with: None,
                memory: Vec::new(),
                sent: None,
                copy: None,
            });
            Ok(())
        })
        .unwrap();
    id
}

fn first_turn(store: &Store, id: &str) -> Turn {
    store.open(id, &|_| true, true).unwrap().turns.remove(0)
}

fn copy_of(store: &Store, id: &str) -> PathBuf {
    PathBuf::from(first_turn(store, id).copy.unwrap())
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Sets the Output folder to `<dir>/blocked/out`, then puts a file where `blocked` was.
fn block(store: &Store, dir: &Path) -> PathBuf {
    let blocked = dir.join("blocked");
    store.set_output(&blocked.join("out")).unwrap();
    std::fs::remove_dir_all(&blocked).unwrap();
    std::fs::write(&blocked, b"a file").unwrap();
    blocked
}

fn store_in(dir: &Path) -> Store {
    Store::new(dir.join("images"))
}

#[test]
fn a_copy_has_a_dated_name_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let out = dir.path().join("out");
    store.set_output(&out).unwrap();
    let first = finished(&store, "a fox: in/the snow?");
    let second = finished(&store, "a fox: in/the snow?");
    let odd = finished(&store, "???");
    let before = store.open(&first, &|_| true, true).unwrap().updated;
    let done = store.copy_missing();
    assert_eq!((done.copied, done.failed), (3, 0), "{done:?}");
    assert_eq!(
        files(&out),
        [
            "2026-12-12_14-03-22_a fox inthe snow.png",
            "2026-12-12_14-03-22_a fox inthe snow_2.png",
            "2026-12-12_14-03-22_picture.png",
        ]
    );
    for id in [&first, &second, &odd] {
        assert!(store.confirmed(&first_turn(&store, id)));
    }
    assert_eq!(
        store.open(&first, &|_| true, true).unwrap().updated,
        before,
        "copying does not move a conversation in the list"
    );
    assert_eq!(store.copy_missing().copied, 0);
    assert_eq!(files(&out).len(), 3);
}

#[test]
fn a_changed_folder_keeps_old_copies_and_takes_only_unconfirmed_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let (old, new) = (dir.path().join("old"), dir.path().join("new"));
    store.set_output(&old).unwrap();
    let kept = finished(&store, "kept");
    let gone = finished(&store, "gone");
    store.copy_missing();
    std::fs::remove_file(copy_of(&store, &gone)).unwrap();
    store.set_output(&new).unwrap();
    assert_eq!(store.output().folder.as_deref(), Some(new.as_path()));
    assert_eq!(store.copy_missing().copied, 1);
    assert_eq!(files(&old).len(), 1);
    assert_eq!(files(&new).len(), 1);
    assert!(copy_of(&store, &kept).starts_with(&old));
    assert!(copy_of(&store, &gone).starts_with(&new));
}

#[test]
fn the_setting_refuses_a_relative_path_and_our_own_storage() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    assert_eq!(store.output().folder, None);
    assert!(store.set_output(Path::new("out")).is_err());
    assert!(
        store
            .set_output(&dir.path().join("images").join("out"))
            .is_err()
    );
    assert_eq!(store.output().folder, None);
    let done = store.copy_missing();
    assert_eq!(done.copied, 0);
    assert!(done.first_error.is_some());
}

#[test]
fn an_old_conversation_without_a_copy_field_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let id = finished(&store, "old");
    let path = store
        .conversations_dir()
        .join(&id)
        .join("conversation.json");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(!text.contains("\"copy\""));
    assert_eq!(first_turn(&store, &id).copy, None);
    assert!(!store.confirmed(&first_turn(&store, &id)));
}

async fn made(images: &Images, prompt: &str) -> Started {
    let started = images.send(send(prompt)).await.unwrap();
    let mut rx = images.subscribe();
    rx.wait_for(|s| s.state == State::Idle && s.last.as_ref().is_some_and(|l| l.0 == started))
        .await
        .unwrap();
    started
}

#[tokio::test]
async fn an_unreachable_folder_keeps_the_picture_and_copies_it_later() {
    let s: Setup = setup(FakeEngine::new(), true);
    let store = s.images.store().clone();
    let dir = tempfile::tempdir().unwrap();
    let blocked = block(&store, dir.path());

    let first = made(&s.images, "a fox").await;
    let turn = first_turn(&store, &first.conversation);
    assert_eq!(turn.status, TurnStatus::Done);
    assert_eq!(turn.copy, None);
    let warning = s.images.status().output_warning.unwrap();
    assert!(warning.starts_with("Could not copy to "), "{warning}");

    std::fs::remove_file(blocked).unwrap();
    assert_eq!(store.copy_missing().copied, 1);
    assert!(store.confirmed(&first_turn(&store, &first.conversation)));

    made(&s.images, "a hen").await;
    assert_eq!(s.images.status().output_warning, None);
    assert_eq!(files(&dir.path().join("blocked").join("out")).len(), 2);
}

#[tokio::test]
async fn the_next_picture_also_copies_the_one_that_failed() {
    let s = setup(FakeEngine::new(), true);
    let store = s.images.store().clone();
    let dir = tempfile::tempdir().unwrap();
    let blocked = block(&store, dir.path());
    let first = made(&s.images, "a fox").await;
    std::fs::remove_file(blocked).unwrap();
    made(&s.images, "a hen").await;
    assert!(store.confirmed(&first_turn(&store, &first.conversation)));
}

#[tokio::test]
async fn delete_needs_a_folder_and_a_confirmed_copy() {
    let s = setup(FakeEngine::new(), true);
    let store = s.images.store().clone();
    let dir = tempfile::tempdir().unwrap();
    let id = made(&s.images, "a fox").await.conversation;
    assert!(matches!(
        s.images.delete_kept(&id),
        Err(ImageError::NoOutput)
    ));
    assert!(matches!(s.images.clear_all(), Err(ImageError::NoOutput)));

    let blocked = block(&store, dir.path());
    let error = s.images.delete_kept(&id).unwrap_err().to_string();
    assert!(error.starts_with("Kept 1 conversation"), "{error}");
    assert_eq!(store.list().len(), 1);

    std::fs::remove_file(blocked).unwrap();
    let out = dir.path().join("blocked").join("out");
    store.copy_missing();
    // A copy deleted by hand is made again before the delete.
    std::fs::remove_file(copy_of(&store, &id)).unwrap();
    s.images.delete_kept(&id).unwrap();
    assert!(store.list().is_empty());
    assert_eq!(files(&out).len(), 1);
}

#[tokio::test]
async fn clear_all_keeps_the_running_and_the_uncopied() {
    let s = setup(slow(), true);
    let store = s.images.store().clone();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    store.set_output(&out).unwrap();
    finished(&store, "good");
    let broken = finished(&store, "broken");
    // No copy and no stored picture left: nothing can be confirmed.
    std::fs::remove_file(store.picture_path(&broken, "pictures/t0001.png").unwrap()).unwrap();
    let running = s.images.send(send("running")).await.unwrap();
    assert!(s.images.delete_kept(&running.conversation).is_err());

    let cleared = s.images.clear_all().unwrap();
    let expected = Cleared {
        deleted: 1,
        kept_busy: 1,
        kept_uncopied: 1,
        folder: out.clone(),
    };
    assert_eq!(cleared, expected);
    assert_eq!(
        cleared.message(),
        format!(
            "Deleted 1 conversation. Kept 1 conversation where a picture is being made. \
             Kept 1 conversation: its pictures could not be copied to {}.",
            out.display()
        )
    );
    assert_eq!(store.list().len(), 2);
    idle(&s.images).await;
}
