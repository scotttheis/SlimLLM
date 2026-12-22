//! Improve in the window, against a fake image engine. Nothing is downloaded.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use eframe::egui;
use slimllm_core::paths::AppPaths;
use slimllm_image::fakes::{FakeEngine, fake_images_improve};
use slimllm_image::store_types::{TurnKind, TurnStatus};
use tokio::runtime::Handle;

use super::*;
use crate::backend::tests::{setup, until};
use crate::image_backend::ImageBackend;
use crate::state::Tool;
use crate::view::tests::{frame, pointer, sized};

struct Rig {
    state: GuiState,
    window: Backend,
    there: Arc<AtomicBool>,
    /// The hub's loader waits for this, so the "download" never touches the network.
    _hold: mpsc::Sender<()>,
    _dir: tempfile::TempDir,
}

/// A window with one finished picture. `there`: the Improve model is downloaded.
async fn rig(there: bool, total_mib: u32) -> Rig {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_roots(dir.path().join("config"), dir.path().join("data"), None);
    std::fs::create_dir_all(dir.path().join("data")).expect("data dir");
    let images_dir = paths.data_dir().join("images");
    let there = Arc::new(AtomicBool::new(there));
    let fake = FakeEngine::new();
    let images = fake_images_improve(&Handle::current(), paths, fake, there.clone(), total_mib);
    let (mut state, mut window, _) = setup(None).await;
    let (hold, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    window.setup.loader = Some(Arc::new(move || {
        if let Ok(wait) = wait.lock() {
            let _ = wait.recv();
        }
        Err("no hub in this test".to_owned())
    }));
    let image = ImageBackend::from_images(Handle::current(), window.tx.clone(), images, images_dir);
    window.set_image_backend(image, &mut state);
    state.image.input = "a red cube".into();
    window.perform(&mut state, Action::Image(ImageAction::Send));
    until(&mut state, &mut window, |s| done_turns(s) == 1).await;
    state.image.improve_ok = true;
    Rig {
        state,
        window,
        there,
        _hold: hold,
        _dir: dir,
    }
}

fn done_turns(state: &GuiState) -> usize {
    let idle = state.image.status.state == State::Idle;
    state.image.current.as_ref().map_or(0, |c| {
        let done = c.turns.iter().filter(|t| t.status == TurnStatus::Done);
        if idle { done.count() } else { 0 }
    })
}

fn first_turn(state: &GuiState) -> String {
    let current = state.image.current.as_ref().expect("a conversation");
    current.turns[0].id.clone()
}

fn last_kind(state: &GuiState) -> Option<TurnKind> {
    state.image.current.as_ref()?.turns.last().map(|t| t.kind)
}

impl Rig {
    fn improve(&mut self) {
        let turn = Some(first_turn(&self.state));
        let action = Action::Image(ImageAction::Improve { turn });
        self.window.perform(&mut self.state, action);
    }

    fn finish_download(&self, result: Result<bool, slimllm_mcp::models_hub::GetError>) {
        let reply = HubReply::DownloadFinished {
            id: MODEL_ID.into(),
            result,
        };
        self.window.tx.send(0, Reply::Hub(reply));
    }
}

fn settle(ctx: &egui::Context, state: &mut GuiState) {
    for _ in 0..4 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn improve_button_shows_only_on_a_big_card_and_asks_for_its_turn() {
    let mut rig = rig(true, 24000).await;
    rig.state.select_tool(Tool::Images);
    let id = card_button_id("Improve", &first_turn(&rig.state));

    rig.state.image.improve_ok = false;
    let ctx = egui::Context::default();
    settle(&ctx, &mut rig.state);
    assert!(ctx.read_response(id).is_none());

    rig.state.image.improve_ok = true;
    settle(&ctx, &mut rig.state);
    let at = ctx.read_response(id).expect("button").rect.center();
    let mut actions = Vec::new();
    for pressed in [None, Some(true), Some(false), None] {
        actions.extend(frame(&ctx, &mut rig.state, pointer(at, pressed)));
    }
    let turn = Some(first_turn(&rig.state));
    let wanted = ImageAction::Improve { turn };
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Image(i) if *i == wanted))
    );
}

#[test]
fn improve_needs_a_24_gb_card() {
    assert!(big_enough(Some(24576)));
    assert!(!big_enough(Some(12288)));
    assert!(!big_enough(None));
}

#[tokio::test(flavor = "multi_thread")]
async fn improve_is_offered_after_a_big_card_is_read() {
    let mut rig = rig(true, 24000).await;
    rig.state.image.improve_ok = false;
    let image = rig.window.image_backend.as_mut().expect("images");
    image.gpu_total = || Some(24576);
    image.check_improve_card();
    until(&mut rig.state, &mut rig.window, |s| s.image.improve_ok).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn improve_phrases_become_the_action_and_other_text_does_not() {
    let mut rig = rig(true, 24000).await;
    for text in [
        "improve the image",
        "  Improve it! ",
        "MAKE IT BETTER QUALITY.",
    ] {
        rig.state.image.input = text.into();
        let got = rig.state.image.take_improve_phrase();
        assert_eq!(got, Some(ImageAction::Improve { turn: None }), "{text}");
        assert!(rig.state.image.input.is_empty());
    }
    rig.state.image.input = "improve it with more blue".into();
    assert_eq!(rig.state.image.take_improve_phrase(), None);
    rig.window
        .perform(&mut rig.state, Action::Image(ImageAction::Send));
    until(&mut rig.state, &mut rig.window, |s| done_turns(s) == 2).await;
    assert_eq!(last_kind(&rig.state), Some(TurnKind::Edit));

    rig.state.image.input = "improve it".into();
    rig.window
        .perform(&mut rig.state, Action::Image(ImageAction::Send));
    assert!(rig.state.image.input.is_empty());
    until(&mut rig.state, &mut rig.window, |s| done_turns(s) == 3).await;
    assert_eq!(last_kind(&rig.state), Some(TurnKind::Improve));

    rig.state.image.improve_ok = false;
    rig.state.image.input = "improve it".into();
    assert_eq!(rig.state.image.take_improve_phrase(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn improve_downloads_a_missing_model_then_runs_once() {
    let mut rig = rig(false, 24000).await;
    rig.improve();
    until(&mut rig.state, &mut rig.window, |s| {
        s.hub.downloading.contains_key(MODEL_ID)
    })
    .await;
    assert_eq!(rig.state.image.notice.as_deref(), Some(DOWNLOADING));
    assert_eq!(done_turns(&rig.state), 1);

    rig.there.store(true, Ordering::SeqCst);
    rig.finish_download(Ok(false));
    until(&mut rig.state, &mut rig.window, |s| done_turns(s) == 2).await;
    assert_eq!(last_kind(&rig.state), Some(TurnKind::Improve));
    assert!(rig.state.image.improve_pending.is_none());
    assert_eq!(rig.state.image.notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn improve_is_dropped_when_the_download_is_cancelled() {
    let mut rig = rig(false, 24000).await;
    rig.improve();
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.improve_pending.is_some()
    })
    .await;
    rig.finish_download(Err(slimllm_mcp::models_hub::GetError::Cancelled));
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.improve_pending.is_none()
    })
    .await;
    assert!(rig.state.image.error.is_some());
    assert_eq!(done_turns(&rig.state), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn improve_on_a_small_card_shows_why() {
    let mut rig = rig(true, 12000).await;
    rig.improve();
    until(&mut rig.state, &mut rig.window, |s| s.image.error.is_some()).await;
    let why = ImageError::CardTooSmall.to_string();
    assert_eq!(rig.state.image.error, Some(why));
    assert_eq!(done_turns(&rig.state), 1);
}
