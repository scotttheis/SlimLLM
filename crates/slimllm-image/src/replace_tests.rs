use crate::worker_tests::{Opts, finished, rig, send, turn_of};

#[tokio::test(flavor = "multi_thread")]
async fn retry_deletes_the_old_picture_and_takes_its_place() {
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("a red apple")).await.unwrap();
    finished(&rig).await;
    let mut edit = send("make it green");
    edit.conversation = Some(first.conversation.clone());
    let second = rig.handle.send(edit).await.unwrap();
    finished(&rig).await;

    let store = &rig.handle.store;
    let output = tempfile::tempdir().unwrap();
    store.set_output(output.path()).unwrap();
    let old = turn_of(&rig, &first);
    let file = store
        .picture_path(&first.conversation, &old.result.unwrap().file)
        .unwrap();
    let copy = store.copy_out(&first.conversation, &first.turn).unwrap();
    assert!(file.is_file() && copy.is_file());

    let again = rig
        .handle
        .retry(&first.conversation, &first.turn)
        .await
        .unwrap();
    // Gone as soon as the retry has started.
    assert!(!file.exists() && !copy.exists());
    finished(&rig).await;

    let c = rig
        .handle
        .store
        .open(&first.conversation, &|_| true, true)
        .unwrap();
    let ids: Vec<&str> = c.turns.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, [again.turn.as_str(), second.turn.as_str()]);
    // The edit made from the old picture can still be retried.
    rig.handle
        .retry(&second.conversation, &second.turn)
        .await
        .unwrap();
    finished(&rig).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_deletes_the_picture_and_never_reuses_its_number() {
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("a red apple")).await.unwrap();
    finished(&rig).await;
    let mut edit = send("make it green");
    edit.conversation = Some(first.conversation.clone());
    let second = rig.handle.send(edit).await.unwrap();
    finished(&rig).await;

    let store = &rig.handle.store;
    let old = turn_of(&rig, &second);
    let file = store
        .picture_path(&first.conversation, &old.result.unwrap().file)
        .unwrap();
    let removed = store
        .remove_turn(&first.conversation, &second.turn)
        .unwrap();
    store.discard(&first.conversation, &removed, false);
    assert!(!file.exists());

    let mut again = send("make it blue");
    again.conversation = Some(first.conversation.clone());
    let third = rig.handle.send(again).await.unwrap();
    finished(&rig).await;
    assert_ne!(third.turn, second.turn);

    // Removing the picture an edit was made from leaves no dangling pointer.
    store.remove_turn(&first.conversation, &first.turn).unwrap();
    let c = store.open(&first.conversation, &|_| true, true).unwrap();
    assert_eq!(c.turns.len(), 1);
    assert!(c.turns[0].inputs.is_empty());
}
