use std::time::Duration;

use slimllm_core::engine::lease;

use crate::fakes::{Call, FakeEngine};
use crate::store_types::TurnStatus;
use crate::worker_tests::{Opts, Rig, finished, rig, send, turn_of};

async fn timer_started(rig: &Rig, sleeps: usize) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while rig.clock.sleeps() < sleeps {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

async fn released(rig: &Rig) {
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(Duration::from_secs(20), rx.wait_for(|s| !s.holds_gpu))
        .await
        .unwrap()
        .unwrap();
}

fn starts(rig: &Rig) -> usize {
    rig.host
        .lock()
        .unwrap()
        .iter()
        .filter(|c| *c == "start_engine")
        .count()
}

#[tokio::test]
async fn idle_release_waits_for_the_timer() {
    let rig = rig(Opts::default());
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    timer_started(&rig, 1).await;
    rig.clock.advance(Duration::from_secs(299));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.handle.status.borrow().holds_gpu);
    assert!(lease::read_lease(&rig.paths).is_some());
    assert_eq!(starts(&rig), 0);
    rig.clock.advance(Duration::from_secs(1));
    released(&rig).await;
    assert!(lease::read_lease(&rig.paths).is_none());
    assert_eq!(starts(&rig), 1);
    assert!(rig.calls.lock().unwrap().contains(&Call::Stop));
    let status = rig.handle.status.borrow().clone();
    assert_eq!(status.state, crate::ops_types::State::Idle);
}

#[tokio::test]
async fn a_callers_own_minutes_replace_the_persons_box() {
    // The box says 0 (never); this caller asks for one minute.
    let rig = rig(Opts {
        idle: Some(crate::worker_types::FOLLOW_SETTING),
        ..Opts::default()
    });
    rig.handle.keep_for(Some(1)).await;
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    timer_started(&rig, 1).await;
    assert!(rig.handle.status.borrow().holds_gpu);
    rig.clock.advance(Duration::from_secs(61));
    released(&rig).await;
}

#[tokio::test]
async fn keep_loaded_stays_until_released() {
    let rig = rig(Opts {
        idle: Some(crate::worker::KEEP_LOADED),
        ..Opts::default()
    });
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    timer_started(&rig, 1).await;
    rig.clock.advance(Duration::from_secs(24 * 60 * 60));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.handle.status.borrow().holds_gpu);
    assert_eq!(starts(&rig), 0);
    rig.handle.release().await.unwrap();
    assert!(lease::read_lease(&rig.paths).is_none());
    assert_eq!(starts(&rig), 1);
}

#[tokio::test]
async fn idle_zero_releases_at_once() {
    let rig = rig(Opts {
        idle: Some(Duration::ZERO),
        ..Opts::default()
    });
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    released(&rig).await;
    assert!(lease::read_lease(&rig.paths).is_none());
    assert_eq!(starts(&rig), 1);
}

#[tokio::test]
async fn new_job_cancels_the_idle_timer() {
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("one")).await.unwrap();
    finished(&rig).await;
    timer_started(&rig, 1).await;
    rig.clock.advance(Duration::from_secs(200));
    let again = crate::ops_types::SendRequest {
        conversation: Some(first.conversation),
        ..send("two")
    };
    rig.handle.send(again).await.unwrap();
    let mut rx = rig.handle.status.clone();
    rx.wait_for(|s| s.last.as_ref().is_some_and(|l| l.0.turn == "t0002"))
        .await
        .unwrap();
    timer_started(&rig, 2).await;
    rig.clock.advance(Duration::from_secs(200));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.handle.status.borrow().holds_gpu);
    rig.clock.advance(Duration::from_secs(100));
    released(&rig).await;
    assert_eq!(starts(&rig), 1);
}

#[tokio::test]
async fn release_during_a_job_cancels_it() {
    let engine = FakeEngine::new().step_delay(Duration::from_millis(100));
    let rig = rig(Opts {
        engine: Some(engine),
        ..Opts::default()
    });
    let started = rig.handle.send(send("slow")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    rig.handle.release().await.unwrap();
    assert_eq!(turn_of(&rig, &started).status, TurnStatus::Stopped);
    assert!(lease::read_lease(&rig.paths).is_none());
    assert!(!rig.handle.status.borrow().holds_gpu);
    assert_eq!(starts(&rig), 1);
}

#[tokio::test]
async fn shutdown_leaves_no_lease() {
    let rig = rig(Opts::default());
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    rig.handle.shutdown().await;
    assert!(lease::read_lease(&rig.paths).is_none());
    assert_eq!(starts(&rig), 1);
}

#[tokio::test]
async fn shutdown_during_a_job_cancels_and_releases() {
    let engine = FakeEngine::new().step_delay(Duration::from_millis(100));
    let rig = rig(Opts {
        engine: Some(engine),
        ..Opts::default()
    });
    let started = rig.handle.send(send("slow")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    rig.handle.shutdown().await;
    assert_eq!(turn_of(&rig, &started).status, TurnStatus::Stopped);
    assert!(lease::read_lease(&rig.paths).is_none());
}
