use slimllm_image::fakes::FakeEngine;
use slimllm_image::store_types::TurnStatus;

use super::*;
use crate::backend::tests::until;
use crate::image_backend::tests::rig;

fn finished(state: &GuiState) -> usize {
    state.image.conversations.iter().map(|c| c.pictures).sum()
}

/// What the window does each frame, until `done`.
async fn run(rig: &mut crate::image_backend::tests::Rig, done: impl Fn(&GuiState) -> bool) {
    for _ in 0..600 {
        rig.window.poll(&mut rig.state);
        if rig.state.queue_ready() {
            rig.image.start_queued(&mut rig.state);
        }
        if done(&rig.state) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("not done: {:?}", rig.state.image);
}

fn queue(rig: &mut crate::image_backend::tests::Rig, prompt: &str) {
    rig.image.perform(&mut rig.state, ImageAction::New);
    rig.state.image.input = prompt.into();
    rig.image.perform(&mut rig.state, ImageAction::Enqueue);
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_histories_are_made_one_after_the_other() {
    let slow = FakeEngine::new().step_delay(Duration::from_millis(30));
    let mut rig = rig(slow).await;
    rig.state.image.input = "a red cube".into();
    rig.image.perform(&mut rig.state, ImageAction::Send);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Working && s.image.current.is_some()
    })
    .await;
    queue(&mut rig, "a blue cube");
    queue(&mut rig, "a green cube");
    assert_eq!(rig.state.image.queue.len(), 2);
    assert!(rig.state.image.input.is_empty(), "free for the next one");
    rig.state.image.input = "being typed".into();

    run(&mut rig, |s| finished(s) == 3 && s.image.queue.len() == 0).await;
    assert_eq!(rig.state.image.conversations.len(), 3);
    assert!(rig.state.image.current.is_none(), "the screen stays put");
    assert_eq!(rig.state.image.input, "being typed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_follow_up_builds_on_the_picture_being_made() {
    let slow = FakeEngine::new().step_delay(Duration::from_millis(30));
    let mut rig = rig(slow).await;
    rig.state.image.input = "a red cube".into();
    rig.image.perform(&mut rig.state, ImageAction::Send);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Working && s.image.current.is_some()
    })
    .await;
    rig.state.image.input = "make it blue".into();
    rig.image.perform(&mut rig.state, ImageAction::Enqueue);
    run(&mut rig, |s| finished(s) == 2).await;
    assert_eq!(rig.state.image.conversations.len(), 1);
    let turns = &rig.state.image.current.as_ref().unwrap().turns;
    assert_eq!(turns[1].status, TurnStatus::Done);
    assert!(!turns[1].inputs.is_empty(), "it edits the first picture");
}

#[test]
fn unloading_holds_the_queue_and_removing_the_last_ends_that() {
    let mut queue = ImageQueue::default();
    queue.pause();
    assert!(!queue.paused, "nothing waits");
    queue.push(new_picture(" a fox "));
    queue.pause();
    assert!(queue.paused);
    queue.remove(0);
    assert!(!queue.paused && queue.len() == 0);
}

#[test]
fn one_that_cannot_start_goes_back_to_the_front() {
    let mut queue = ImageQueue::default();
    queue.push(new_picture("first"));
    queue.push(new_picture("second"));
    let first = queue.take_next().unwrap();
    assert!(queue.take_next().is_none(), "one at a time");
    assert!(queue.answered(Some((first, ImageError::Busy))).is_none());
    assert!(!queue.paused, "it is tried again");
    let first = queue.take_next().unwrap();
    assert_eq!(first.prompt, "first");
    let said = queue.answered(Some((first, ImageError::NeedsModel)));
    assert!(said.is_some() && queue.paused && queue.len() == 2);
}
