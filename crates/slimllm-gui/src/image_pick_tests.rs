use slimllm_image::fakes::FakeEngine;
use slimllm_image::ops_types::State;
use slimllm_image::store_types::{Input, TurnStatus};

use crate::backend::tests::until;
use crate::image_backend::tests::{Rig, rig};
use crate::image_state::ImageAction;

/// Sends `prompt` and waits until the chat has `pictures` finished ones.
async fn make(rig: &mut Rig, prompt: &str, pictures: usize) {
    rig.state.image.input = prompt.into();
    rig.image.perform(&mut rig.state, ImageAction::Send);
    until(&mut rig.state, &mut rig.window, |s| {
        let done = |c: &slimllm_image::store_types::Conversation| {
            let turns = c.turns.iter();
            turns.filter(|t| t.status == TurnStatus::Done).count() == pictures
        };
        s.image.current.as_ref().is_some_and(done) && s.image.status.state == State::Idle
    })
    .await;
}

fn turn_id(rig: &Rig, at: usize) -> String {
    rig.state.image.current.as_ref().unwrap().turns[at]
        .id
        .clone()
}

fn made_from(rig: &Rig, at: usize) -> Vec<Input> {
    let turns = &rig.state.image.current.as_ref().unwrap().turns;
    turns[at].inputs.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_changes_the_picked_picture_and_the_next_one_the_newest() {
    let mut rig = rig(FakeEngine::new()).await;
    make(&mut rig, "a red cube", 1).await;
    make(&mut rig, "make it blue", 2).await;
    let first = turn_id(&rig, 0);

    rig.state.image.start_fresh = true;
    rig.state.image.pick(&first);
    assert!(!rig.state.image.start_fresh, "one or the other");
    make(&mut rig, "make it green", 3).await;
    assert_eq!(made_from(&rig, 2), [Input::Turn { turn: first }]);
    assert!(rig.state.image.picked.is_none());

    let third = turn_id(&rig, 2);
    make(&mut rig, "make it shine", 4).await;
    assert_eq!(made_from(&rig, 3), [Input::Turn { turn: third }]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_message_keeps_its_picked_picture() {
    let mut rig = rig(FakeEngine::new()).await;
    make(&mut rig, "a red cube", 1).await;
    make(&mut rig, "make it blue", 2).await;
    let first = turn_id(&rig, 0);
    rig.state.image.pick(&first);
    rig.state.image.input = "make it green".into();
    rig.image.perform(&mut rig.state, ImageAction::Enqueue);
    let request = rig.state.image.queue.take_next().expect("it waits");
    assert_eq!(request.base.as_deref(), Some(first.as_str()));

    rig.state.image.input = "and then this".into();
    rig.state.image.enqueue();
    rig.state.image.queue.answered(None);
    let request = rig.state.image.queue.take_next().expect("it waits");
    assert_eq!(request.base, None, "the newest when its turn comes");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pick_goes_by_a_second_press_with_its_chat_or_with_its_picture() {
    let mut rig = rig(FakeEngine::new()).await;
    make(&mut rig, "a red cube", 1).await;
    let first = turn_id(&rig, 0);
    let image = &mut rig.state.image;
    image.pick(&first);
    assert!(image.picked_turn().is_some());
    image.pick(&first);
    assert!(image.picked.is_none());

    image.pick(&first);
    let chat = image.current.take().unwrap();
    assert!(image.picked_turn().is_none(), "the picture is gone");
    image.current = Some(chat);
    image.new_conversation();
    assert!(image.picked.is_none());
}
