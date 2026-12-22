//! Which model the worker starts for which kind of job.

use std::time::Duration;

use crate::api::{Size, Variant};
use crate::fakes::{Call, FakeEngine};
use crate::ops_types::{SendRequest, Started, State};
use crate::store_types::{Input, Turn, TurnKind, TurnStatus};
use crate::worker_tests::{Opts, Rig, rig, send, turn_of};

async fn ended(rig: &Rig, job: &Started) -> Turn {
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| s.state == State::Idle && s.last.as_ref().is_some_and(|l| l.0 == *job)),
    )
    .await
    .unwrap()
    .unwrap();
    turn_of(rig, job)
}

/// A new conversation holding one stored Improve turn without inputs; its ids.
fn stored_improve(rig: &Rig) -> Started {
    let store = &rig.handle.store;
    let conversation = store.create("a fox").unwrap().id;
    let turn = improve_turn(vec![]);
    let id = turn.id.clone();
    store
        .update(&conversation, |c| {
            c.turns.push(turn.clone());
            Ok(())
        })
        .unwrap();
    Started {
        conversation,
        turn: id,
    }
}

fn improve_turn(inputs: Vec<Input>) -> Turn {
    Turn {
        id: "t0002".into(),
        kind: TurnKind::Improve,
        prompt: "a fox".into(),
        created: slimllm_core::chats::now(),
        inputs,
        size: Size {
            width: 1024,
            height: 1024,
        },
        status: TurnStatus::Failed,
        error: None,
        result: None,
        made_with: None,
        memory: vec![],
        sent: None,
        copy: None,
    }
}

/// The engine calls so far without the pictures: `Some(variant)` is a prepare, `None` a stop.
fn engine_calls(rig: &Rig) -> Vec<Option<Variant>> {
    rig.calls
        .lock()
        .unwrap()
        .iter()
        .filter_map(|c| match c {
            Call::Prepare(_, variant) => Some(Some(*variant)),
            Call::Stop => Some(None),
            Call::Generate(_) => None,
        })
        .collect()
}

#[tokio::test]
async fn the_engine_switches_for_improve_and_back() {
    use Variant::{Improve, Normal};
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("a fox")).await.unwrap();
    let normal = ended(&rig, &first).await.made_with.unwrap();
    let steps = crate::Catalog::built_in().unwrap().generation.steps;
    assert_eq!(
        (normal.bundle.as_str(), normal.steps),
        ("fake-bundle", steps)
    );

    let turn = improve_turn(vec![Input::Turn {
        turn: first.turn.clone(),
    }]);
    rig.handle
        .store
        .update(&first.conversation, |c| {
            c.turns.push(turn.clone());
            Ok(())
        })
        .unwrap();
    let improved = rig
        .handle
        .retry(&first.conversation, "t0002")
        .await
        .unwrap();
    let improved = ended(&rig, &improved).await;
    assert_eq!(improved.status, TurnStatus::Done, "{:?}", improved.error);
    assert_eq!(improved.kind, TurnKind::Improve);
    let made = improved.made_with.unwrap();
    assert_eq!(
        (made.bundle.as_str(), made.steps),
        ("qwen-image-2.1-omni-improve", 35)
    );

    for words in ["two", "three"] {
        let next = SendRequest {
            conversation: Some(first.conversation.clone()),
            ..send(words)
        };
        let job = rig.handle.send(next).await.unwrap();
        assert_eq!(ended(&rig, &job).await.status, TurnStatus::Done);
    }
    let want = [
        Some(Normal),
        None,
        Some(Improve),
        None,
        Some(Normal),
        Some(Normal),
    ];
    assert_eq!(engine_calls(&rig), want);
}

#[tokio::test]
async fn load_uses_the_normal_model_after_an_improve() {
    let rig = rig(Opts::default());
    let stored = stored_improve(&rig);
    let job = rig
        .handle
        .retry(&stored.conversation, &stored.turn)
        .await
        .unwrap();
    ended(&rig, &job).await;
    rig.handle.load().await.unwrap();
    let want = [Some(Variant::Improve), None, Some(Variant::Normal)];
    assert_eq!(engine_calls(&rig), want);
}

#[tokio::test]
async fn the_smaller_retry_keeps_the_improve_model() {
    let rig = rig(Opts {
        engine: Some(FakeEngine::new().fail_memory_once()),
        ..Opts::default()
    });
    let stored = stored_improve(&rig);
    let job = rig
        .handle
        .retry(&stored.conversation, &stored.turn)
        .await
        .unwrap();
    assert_eq!(ended(&rig, &job).await.status, TurnStatus::Done);
    let improve = Some(Variant::Improve);
    assert_eq!(engine_calls(&rig), [improve, None, improve]);
}
