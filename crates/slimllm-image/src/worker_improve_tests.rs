//! Improve through `Images`, with fakes.

use std::sync::atomic::Ordering;

use crate::api::Variant;
use crate::error::ImageError;
use crate::fakes::{Call, FakeEngine};
use crate::ops_tests::{Setup, idle, send, setup};
use crate::ops_types::{SendRequest, Started};
use crate::plan::Memory;
use crate::store_types::{Conversation, Input, TurnKind, TurnStatus};

fn open(s: &Setup, id: &str) -> Conversation {
    s.images.store().open(id, &|_| true, true).unwrap()
}

/// A conversation of two finished turns: a new picture and a change to it.
async fn two_turns(s: &Setup) -> String {
    let first = s.images.send(send("a fox")).await.unwrap();
    idle(&s.images).await;
    let second = SendRequest {
        conversation: Some(first.conversation.clone()),
        ..send("make it blue")
    };
    s.images.send(second).await.unwrap();
    idle(&s.images).await;
    first.conversation
}

async fn improved(s: &Setup, conversation: &str, turn: Option<&str>) -> Started {
    let started = s.images.improve(conversation, turn).await.unwrap();
    idle(&s.images).await;
    started
}

fn set_status(s: &Setup, conversation: &str, index: usize, status: TurnStatus) {
    s.images
        .store()
        .update(conversation, |c| {
            c.turns[index].status = status;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn improve_adds_a_turn_and_leaves_the_others_alone() {
    let engine = FakeEngine::new();
    let calls = engine.calls();
    let s = setup(engine, true);
    let id = two_turns(&s).await;
    let before = open(&s, &id);
    let old = serde_json::to_string(&before.turns).unwrap();
    s.images.improve_ready().unwrap();

    let started = improved(&s, &id, Some("t0001")).await;

    assert_eq!(started.turn, "t0003");
    let after = open(&s, &id);
    assert_eq!(serde_json::to_string(&after.turns[..2]).unwrap(), old);
    let (source, new) = (&after.turns[0], &after.turns[2]);
    assert_eq!(new.status, TurnStatus::Done, "{:?}", new.error);
    assert_eq!(new.kind, TurnKind::Improve);
    assert_eq!(
        new.inputs,
        [Input::Turn {
            turn: "t0001".into()
        }]
    );
    assert_eq!(
        (&new.prompt, &new.memory, new.size),
        (&source.prompt, &source.memory, source.size)
    );
    let seed = new.made_with.as_ref().unwrap().seed;
    assert!(!before.used_seeds().contains(&seed));
    let calls = calls.lock().unwrap();
    let variant = calls.iter().rev().find_map(|c| match c {
        Call::Prepare(_, variant) => Some(*variant),
        _ => None,
    });
    assert_eq!(variant, Some(Variant::Improve));
}

#[tokio::test]
async fn improve_takes_the_latest_finished_picture_and_can_repeat() {
    let s = setup(FakeEngine::new(), true);
    let id = two_turns(&s).await;
    set_status(&s, &id, 1, TurnStatus::Failed);
    improved(&s, &id, None).await;
    // Turn 2 did not finish, so turn 1 was the latest picture; now the Improve turn is.
    improved(&s, &id, None).await;
    let c = open(&s, &id);
    for (index, from) in [(2, "t0001"), (3, "t0003")] {
        assert_eq!(c.turns[index].kind, TurnKind::Improve);
        assert_eq!(c.turns[index].status, TurnStatus::Done);
        assert_eq!(c.turns[index].inputs, [Input::Turn { turn: from.into() }]);
    }
}

#[tokio::test]
async fn improve_refuses_a_picture_that_is_not_finished() {
    let s = setup(FakeEngine::new(), true);
    let id = two_turns(&s).await;
    for (status, turn) in [
        (TurnStatus::Running, Some("t0002")),
        (TurnStatus::Failed, Some("t0002")),
        (TurnStatus::Failed, Some("t0009")),
    ] {
        set_status(&s, &id, 1, status);
        let error = s.images.improve(&id, turn).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "That picture is not finished, so it cannot be improved."
        );
    }
    set_status(&s, &id, 0, TurnStatus::Stopped);
    assert!(matches!(
        s.images.improve(&id, None).await,
        Err(ImageError::BadRequest(_))
    ));
    assert_eq!(open(&s, &id).turns.len(), 2);
}

#[tokio::test]
async fn improve_needs_a_big_card_and_then_the_model() {
    let s = setup(FakeEngine::new(), true);
    let id = two_turns(&s).await;
    s.improve_there.store(false, Ordering::SeqCst);
    s.probe.set(Some(Memory {
        vram_total_mib: 16384,
        vram_free_mib: 16000,
        ram_free_mib: 32000,
    }));
    // The card is checked first.
    assert!(matches!(
        s.images.improve_ready(),
        Err(ImageError::CardTooSmall)
    ));
    assert!(matches!(
        s.images.improve(&id, None).await,
        Err(ImageError::CardTooSmall)
    ));
    s.probe.set(Some(Memory {
        vram_total_mib: 24576,
        vram_free_mib: 23500,
        ram_free_mib: 32000,
    }));
    assert!(matches!(
        s.images.improve_ready(),
        Err(ImageError::NeedsImproveModel)
    ));
    assert!(matches!(
        s.images.improve(&id, None).await,
        Err(ImageError::NeedsImproveModel)
    ));
    assert_eq!(open(&s, &id).turns.len(), 2);
}

#[tokio::test]
async fn retry_of_a_failed_improve_stays_an_improve() {
    let s = setup(FakeEngine::new(), true);
    let id = two_turns(&s).await;
    improved(&s, &id, Some("t0001")).await;
    set_status(&s, &id, 2, TurnStatus::Failed);
    s.images.retry(&id, "t0003").await.unwrap();
    idle(&s.images).await;
    let again = &open(&s, &id).turns[2];
    assert_eq!(again.kind, TurnKind::Improve);
    assert_eq!(again.status, TurnStatus::Done, "{:?}", again.error);
    assert_eq!(
        again.inputs,
        [Input::Turn {
            turn: "t0001".into()
        }]
    );
}
