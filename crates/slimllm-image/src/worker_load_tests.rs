use std::time::Duration;

use slimllm_core::engine::lease::{self, Lease};

use crate::error::ImageError;
use crate::fakes::{Call, FakeEngine};
use crate::ops_types::State;
use crate::worker_tests::{Opts, Rig, finished, rig, send};

async fn state_is(rig: &Rig, state: State, holds: bool) {
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| s.state == state && s.holds_gpu == holds),
    )
    .await
    .unwrap()
    .unwrap();
}

#[tokio::test]
async fn load_takes_the_card_and_keeps_it_past_the_idle_time() {
    let rig = rig(Opts {
        idle: Some(Duration::ZERO),
        ..Opts::default()
    });
    rig.handle.load().await.unwrap();
    let status = rig.handle.status.borrow().clone();
    assert!(status.loaded && status.holds_gpu);
    assert_eq!(status.state, State::Idle);
    assert!(lease::read_lease(&rig.paths).is_some());
    // A picture uses the loaded engine and leaves it loaded.
    rig.handle.send(send("x")).await.unwrap();
    finished(&rig).await;
    rig.clock.advance(Duration::from_secs(3600));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.handle.status.borrow().loaded);
    rig.handle.release().await.unwrap();
    let status = rig.handle.status.borrow().clone();
    assert!(!status.loaded && !status.holds_gpu);
    assert!(lease::read_lease(&rig.paths).is_none());
}

#[tokio::test]
async fn unload_during_loading_stops_it() {
    let engine = FakeEngine::new().prepare_delay(Duration::from_secs(600));
    let rig = rig(Opts {
        engine: Some(engine),
        ..Opts::default()
    });
    let handle_status = rig.handle.status.clone();
    let (loaded, ()) = tokio::join!(rig.handle.load(), async {
        state_is(&rig, State::Loading, true).await;
        assert!(matches!(
            rig.handle.send(send("x")).await,
            Err(ImageError::Busy)
        ));
        rig.handle.release().await.unwrap();
    });
    assert!(matches!(loaded, Err(ImageError::Cancelled)));
    assert!(!handle_status.borrow().loaded);
    assert!(lease::read_lease(&rig.paths).is_none());
    assert!(rig.calls.lock().unwrap().contains(&Call::Stop));
}

#[tokio::test]
async fn load_is_refused_while_audio_holds_the_card() {
    let rig = rig(Opts::default());
    lease::write_lease(&rig.paths, &Lease::for_this_process("speech")).unwrap();
    let error = rig.handle.load().await.unwrap_err();
    assert!(matches!(error, ImageError::GpuBusy(_)), "{error}");
    assert!(error.to_string().contains("Audio"), "{error}");
    assert_eq!(rig.handle.status.borrow().state, State::Idle);
    assert!(rig.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn load_without_the_model_takes_nothing() {
    let rig = rig(Opts {
        no_bundle: true,
        ..Opts::default()
    });
    assert!(matches!(
        rig.handle.load().await,
        Err(ImageError::NeedsModel)
    ));
    assert!(lease::read_lease(&rig.paths).is_none());
}

#[tokio::test]
async fn a_forced_release_from_outside_unloads() {
    let rig = rig(Opts::default());
    rig.handle.load().await.unwrap();
    lease::remove_lease(&rig.paths);
    // The check runs on the worker's clock.
    let rx = rig.handle.status.clone();
    tokio::time::timeout(Duration::from_secs(20), async {
        while rx.borrow().loaded {
            rig.clock.advance(Duration::from_secs(2));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
