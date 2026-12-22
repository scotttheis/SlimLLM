use std::time::Duration;

use slimllm_core::paths::AppPaths;

use crate::fakes::{FakeEngine, fake_images};
use crate::ops::Images;
use crate::ops_types::{SendRequest, Started, State};
use crate::store_types::{Input, Turn, TurnKind, TurnStatus};

async fn settle(images: &Images, started: &Started) -> Turn {
    let mut status = images.subscribe();
    let done = status.wait_for(|s| s.state == State::Idle && s.current.is_none());
    tokio::time::timeout(Duration::from_secs(30), done)
        .await
        .expect("the job ends")
        .expect("the worker runs");
    let conversation = images.open(&started.conversation).unwrap();
    let turn = conversation.turns.iter().find(|t| t.id == started.turn);
    turn.expect("the turn is stored").clone()
}

fn message(conversation: Option<String>, prompt: &str) -> SendRequest {
    SendRequest {
        conversation,
        prompt: prompt.to_string(),
        attach: Vec::new(),
        base: None,
        size: None,
        fresh: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_upscaled_and_later_edits_use_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_roots(dir.path().join("config"), dir.path().join("data"), None);
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    let images = fake_images(&tokio::runtime::Handle::current(), paths, FakeEngine::new());

    let first = images.send(message(None, "a red fox")).await.unwrap();
    let original = settle(&images, &first).await;
    let chat = first.conversation.clone();

    let started = images.upscale(&chat, &first.turn, 2).await.unwrap();
    let big = settle(&images, &started).await;
    assert_eq!(big.status, TurnStatus::Done, "{:?}", big.error);
    assert_eq!(big.kind, TurnKind::Upscale);
    let (small, result) = (original.result.unwrap(), big.result.unwrap());
    assert_eq!(result.width, small.width * 2);
    assert_eq!(result.height, small.height * 2);

    assert!(images.upscale(&chat, &started.turn, 2).await.is_err());
    assert!(images.retry(&chat, &started.turn).await.is_err());
    assert!(images.upscale(&chat, &first.turn, 3).await.is_err());

    let edit = images
        .send(message(Some(chat.clone()), "make it blue"))
        .await
        .unwrap();
    let edited = settle(&images, &edit).await;
    assert_eq!(edited.inputs, [Input::Turn { turn: first.turn }]);
}
