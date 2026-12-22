//! Delete and Clear history, from the row menu's action to the files on disk.

use super::*;

async fn made(rig: &mut Rig, prompt: &str) -> String {
    rig.image.perform(&mut rig.state, ImageAction::New);
    send(rig, prompt).await;
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done) && !s.image.conversations.is_empty()
    })
    .await;
    rig.state.image.current.as_ref().expect("open").id.clone()
}

fn ids(state: &GuiState) -> Vec<String> {
    state
        .image
        .conversations
        .iter()
        .map(|c| c.id.clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_a_folder_asks_for_one_and_cancel_keeps_everything() {
    let mut rig = rig(FakeEngine::new()).await;
    let id = made(&mut rig, "a red cube").await;
    fake_desktop(&mut rig, None);
    let ask = ImageAction::AskDelete { id: id.clone() };
    rig.image.perform(&mut rig.state, ask.clone());
    let confirm = rig.state.image.confirm.take().expect("window");
    assert!(confirm.needs_folder);

    // Pick folder, then cancel the system's picker: nothing is asked and nothing is gone.
    rig.state.image.after_pick = Some(confirm.what);
    rig.image.perform(&mut rig.state, ImageAction::PickOutput);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.after_pick.is_none()
    })
    .await;
    assert!(rig.state.image.confirm.is_none());
    assert_eq!(rig.image.images.store().list().len(), 1);

    // After a real pick the copies are made and "Are you sure?" follows.
    let out = tempfile::tempdir().expect("temp dir");
    fake_desktop(&mut rig, Some(out.path().to_path_buf()));
    rig.image.perform(&mut rig.state, ask);
    let confirm = rig.state.image.confirm.take().expect("window");
    rig.state.image.after_pick = Some(confirm.what);
    rig.image.perform(&mut rig.state, ImageAction::PickOutput);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.confirm.is_some()
    })
    .await;
    assert!(!rig.state.image.confirm.as_ref().expect("sure").needs_folder);
    assert_eq!(std::fs::read_dir(out.path()).expect("copies").count(), 1);
    assert_eq!(rig.image.images.store().list().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn confirmed_delete_removes_the_conversation_and_keeps_its_picture() {
    let mut rig = rig(FakeEngine::new()).await;
    let id = made(&mut rig, "a red cube").await;
    let out = tempfile::tempdir().expect("temp dir");
    let store = rig.image.images.store();
    store.set_output(out.path()).expect("output");
    rig.image
        .perform(&mut rig.state, ImageAction::AskDelete { id: id.clone() });
    assert!(!rig.state.image.confirm.take().expect("sure").needs_folder);
    rig.image
        .perform(&mut rig.state, ImageAction::Delete { id });
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.conversations.is_empty()
    })
    .await;
    assert!(rig.state.image.current.is_none());
    assert!(rig.state.image.error.is_none());
    assert!(rig.image.images.store().list().is_empty());
    assert_eq!(std::fs::read_dir(out.path()).expect("copies").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_that_cannot_be_copied_keeps_its_conversation() {
    let mut rig = rig(FakeEngine::new()).await;
    let id = made(&mut rig, "a red cube").await;
    let out = tempfile::tempdir().expect("temp dir");
    let folder = out.path().join("pictures");
    let store = rig.image.images.store();
    store.set_output(&folder).expect("output");
    // A file where the folder was: no copy can be written there.
    std::fs::remove_dir_all(&folder).expect("remove");
    std::fs::write(&folder, b"x").expect("block");

    rig.image
        .perform(&mut rig.state, ImageAction::Delete { id: id.clone() });
    until(&mut rig.state, &mut rig.window, |s| s.image.error.is_some()).await;
    let kept = format!(
        "Kept 1 conversation: its pictures could not be copied to {}.",
        folder.display()
    );
    assert_eq!(rig.state.image.error.as_deref(), Some(kept.as_str()));
    assert_eq!(ids(&rig.state), std::slice::from_ref(&id));
    assert!(rig.state.image.current.is_some());

    rig.image.perform(&mut rig.state, ImageAction::ClearAll);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.notice.is_some()
    })
    .await;
    let note = rig.state.image.notice.clone().expect("note");
    assert!(note.starts_with("Kept 1 conversation"), "{note}");
    assert_eq!(ids(&rig.state), [id]);
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_history_deletes_every_copied_conversation_and_rename_saves() {
    let mut rig = rig(FakeEngine::new()).await;
    let first = made(&mut rig, "a red cube").await;
    made(&mut rig, "a blue ball").await;
    rig.image.perform(
        &mut rig.state,
        ImageAction::Rename {
            id: first.clone(),
            title: "  Cube  ".into(),
        },
    );
    let renamed = rig.state.image.conversations.iter().find(|c| c.id == first);
    assert_eq!(renamed.expect("row").title, "Cube");
    rig.image.perform(
        &mut rig.state,
        ImageAction::Rename {
            id: first,
            title: "  ".into(),
        },
    );
    assert_eq!(
        rig.state.image.error.as_deref(),
        Some("The title cannot be empty.")
    );

    let out = tempfile::tempdir().expect("temp dir");
    let store = rig.image.images.store();
    store.set_output(out.path()).expect("output");
    rig.image.perform(&mut rig.state, ImageAction::AskClearAll);
    let confirm = rig.state.image.confirm.take().expect("window");
    assert_eq!(confirm.what, Doomed::All);
    rig.image.perform(&mut rig.state, ImageAction::ClearAll);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.conversations.is_empty()
    })
    .await;
    assert_eq!(
        rig.state.image.notice.as_deref(),
        Some("Deleted 2 conversations.")
    );
    assert!(rig.state.image.current.is_none());
    assert_eq!(std::fs::read_dir(out.path()).expect("copies").count(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_deletes_the_picture_and_puts_the_words_back() {
    let mut rig = rig(FakeEngine::new()).await;
    let id = made(&mut rig, "a red cube").await;
    let turn = rig.state.image.current.as_ref().expect("open").turns[0].clone();
    let file = &turn.result.as_ref().expect("picture").file;
    let store = rig.image.images.store();
    let picture = store.picture_path(&id, file).expect("path");
    assert!(picture.is_file());

    rig.image
        .perform(&mut rig.state, ImageAction::Undo { turn: turn.id });
    assert!(rig.state.image.error.is_none());
    assert!(!picture.exists());
    assert_eq!(rig.state.image.input, "a red cube");
    let left = rig.state.image.current.as_ref().expect("still open");
    assert!(left.turns.is_empty());
}

#[test]
fn attach_remembers_the_folder_of_the_last_picture() {
    let mut state = crate::view::tests::state();
    let folder = std::path::Path::new("trips").join("beach");
    state.on_image_reply(ImageReply::Attached(folder.join("one.png")));
    assert_eq!(state.image.attach_dir, Some(folder));
}
