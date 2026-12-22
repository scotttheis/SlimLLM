use std::time::Duration;

use slimllm_core::engine::lease;
use slimllm_core::paths::AppPaths;
use slimllm_image::fakes::{FakeEngine, fake_images};
use slimllm_image::ops::Images;
use slimllm_image::ops_types::State;
use tokio::runtime::Handle;

use super::*;
use crate::backend::Backend;
use crate::backend::tests::{setup, until};
use crate::image_backend::ImageBackend;
use crate::image_state::ImageAction;
use crate::state::{Action, Role};

#[cfg(feature = "audio")]
#[test]
fn images_shows_a_release_button_for_audio_and_preserves_active_generation() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.image.enabled = true;
    state.tool = Tool::Images;
    state.audio.lease = Some(lease::Lease::for_this_process("qwen"));
    draw(&ctx, &mut state, vec![]);
    state.audio.generating = true;
    draw(&ctx, &mut state, vec![]);
    draw(&ctx, &mut state, vec![]);
    let at = ctx
        .read_response(release_id())
        .expect("visible release during generation")
        .rect
        .center();
    assert!(!click(&ctx, &mut state, at).iter().any(|action| matches!(
        action,
        Action::Audio(crate::audio_state::AudioAction::Release)
    )));
    state.audio.generating = false;
    draw(&ctx, &mut state, vec![]);
    draw(&ctx, &mut state, vec![]);
    let at = ctx.read_response(release_id()).unwrap().rect.center();
    assert!(click(&ctx, &mut state, at).iter().any(|action| matches!(
        action,
        Action::Audio(crate::audio_state::AudioAction::Release)
    )));
    assert!(state.audio.busy);
}

#[cfg(feature = "audio")]
#[test]
fn audio_offers_to_release_images_only_when_audio_needs_the_gpu() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.tool = Tool::Audio;
    state.image.status.holds_gpu = true;
    state.audio.lease = Some(lease::Lease::new(Owner::Images, "picture-model"));
    state.audio.device = slimllm_audio::traits::Device::Cpu;
    draw(&ctx, &mut state, vec![]);
    assert!(ctx.read_response(release_id()).is_none());
    state.audio.device = slimllm_audio::traits::Device::Gpu;
    draw(&ctx, &mut state, vec![]);
    let at = ctx
        .read_response(release_id())
        .expect("release Images")
        .rect
        .center();
    assert!(
        click(&ctx, &mut state, at)
            .iter()
            .any(|action| matches!(action, Action::Image(ImageAction::Unload)))
    );
}

fn chat_model(status: &str) -> slimllm_core::engine::models::ModelEntry {
    slimllm_core::engine::models::ModelEntry {
        id: "chat-model".into(),
        status: Some(status.into()),
        size_bytes: None,
    }
}

/// 1.0.7 said nothing: Chat takes no lease, and only leases were looked at.
#[test]
fn a_loaded_chat_model_can_be_released_from_audio_and_images() {
    let tools = [
        Tool::Images,
        #[cfg(feature = "audio")]
        Tool::Audio,
    ];
    for tool in tools {
        let ctx = egui::Context::default();
        let mut state = crate::view::tests::state();
        state.tool = tool;
        draw(&ctx, &mut state, vec![]);
        assert!(ctx.read_response(release_id()).is_none(), "nothing loaded");
        state.model_list.models.push(chat_model("loaded"));
        assert!(state.follows_chat_model());
        draw(&ctx, &mut state, vec![]);
        draw(&ctx, &mut state, vec![]);
        let at = ctx.read_response(release_id()).expect("the notice").rect;
        let actions = click(&ctx, &mut state, at.center());
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::UnloadModel(m) if m == "chat-model")),
            "{tool:?}: {actions:?}"
        );
        state.on_model_op(false, "chat-model", Ok(()));
        draw(&ctx, &mut state, vec![]);
        draw(&ctx, &mut state, vec![]);
        assert!(ctx.read_response(release_id()).is_none(), "released");
        assert!(state.image_gpu_blocked().is_none());
    }
}

#[test]
fn chat_shows_no_notice_about_its_own_model() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.model_list.models.push(chat_model("loaded"));
    state.tool = Tool::Chat;
    draw(&ctx, &mut state, vec![]);
    assert!(ctx.read_response(release_id()).is_none());
    #[cfg(feature = "audio")]
    {
        state.tool = Tool::Audio;
        state.audio.device = slimllm_audio::traits::Device::Cpu;
        draw(&ctx, &mut state, vec![]);
        assert!(
            ctx.read_response(release_id()).is_none(),
            "speech on the processor does not need the card"
        );
    }
}

#[test]
fn loading_images_prompts_before_replacing_a_loaded_chat_model() {
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    state.tool = Tool::Images;
    state
        .model_list
        .models
        .push(slimllm_core::engine::models::ModelEntry {
            id: "chat-model".into(),
            status: Some("loaded".into()),
            size_bytes: None,
        });
    let mut actions = vec![Action::Image(ImageAction::Load)];
    ctx.run_ui(crate::view::tests::sized(1200.0, 800.0), |ui| {
        confirm_images_handoff(ui.ctx(), &mut state, &mut actions);
    })
    .drop_without_applying_deltas();
    assert!(actions.is_empty());
    assert_eq!(state.image.confirm_gpu_action, Some(ImageAction::Load));

    draw(&ctx, &mut state, vec![]);
    draw(&ctx, &mut state, vec![]);
    let at = ctx
        .read_response(confirm_images_release_id())
        .unwrap()
        .rect
        .center();
    assert!(
        click(&ctx, &mut state, at)
            .iter()
            .any(|action| matches!(action, Action::Image(ImageAction::Load)))
    );
    assert!(state.image.confirm_gpu_action.is_none());
}

fn draw(ctx: &egui::Context, state: &mut GuiState, events: Vec<egui::Event>) -> Vec<Action> {
    let mut input = crate::view::tests::sized(1200.0, 800.0);
    input.events = events;
    crate::view::tests::frame(ctx, state, input)
}

fn click(ctx: &egui::Context, state: &mut GuiState, pos: egui::Pos2) -> Vec<Action> {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    draw(ctx, state, vec![egui::Event::PointerMoved(pos)]);
    draw(ctx, state, vec![button(true)]);
    draw(ctx, state, vec![button(false)])
}

struct Rig {
    _dir: tempfile::TempDir,
    paths: AppPaths,
    state: GuiState,
    window: Backend,
}

async fn rig(engine: FakeEngine) -> Rig {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_roots(dir.path().join("config"), dir.path().join("data"), None);
    std::fs::create_dir_all(dir.path().join("data")).expect("data dir");
    let images = fake_images(&Handle::current(), paths.clone(), engine);
    let (mut state, mut window, _) = setup(Some("chat-model")).await;
    let images_dir = paths.data_dir().join("images");
    let image = ImageBackend::from_images(Handle::current(), window.tx.clone(), images, images_dir);
    window.set_image_backend(image, &mut state);
    Rig {
        _dir: dir,
        paths,
        state,
        window,
    }
}

impl Rig {
    fn images(&self) -> std::sync::Arc<Images> {
        self.window
            .image_backend
            .as_ref()
            .expect("image backend")
            .images()
    }

    async fn load(&mut self) {
        let action = Action::Image(ImageAction::Load);
        self.window.perform(&mut self.state, action);
        until(&mut self.state, &mut self.window, |s| {
            s.image.status.loaded && s.image.status.state == State::Idle
        })
        .await;
    }

    /// Types `text` and presses Send; false when Send does nothing.
    fn send(&mut self, text: &str) -> bool {
        self.state.input = text.into();
        let Some(action) = self.state.submit() else {
            return false;
        };
        self.window.perform(&mut self.state, action);
        true
    }
}

fn answered(state: &GuiState) -> bool {
    state.streaming.is_none()
        && state
            .lines
            .iter()
            .any(|l| l.role == Role::Assistant && !l.text.is_empty())
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_never_unloads_the_picture_model_by_itself() {
    let mut rig = rig(FakeEngine::new()).await;
    rig.load().await;
    assert!(!rig.send("hello"));
    assert_eq!(rig.state.input, "hello");
    let why = rig.state.chat_send_blocked();
    assert_eq!(why.as_deref(), Some(PICTURE_LOADED));
    assert!(rig.state.draw_this_blocked().is_some());
    assert!(rig.images().status().holds_gpu);
    // Asked for: Unload, then the message goes.
    let unload = Action::Image(ImageAction::Unload);
    rig.window.perform(&mut rig.state, unload);
    until(&mut rig.state, &mut rig.window, |s| {
        !s.image.status.holds_gpu && s.image.status.state == State::Idle
    })
    .await;
    assert!(!lease::lease_file(&rig.paths).exists());
    assert!(rig.send("hello"));
    until(&mut rig.state, &mut rig.window, answered).await;
    // Redo and Resume wait for the card in the same way.
    rig.load().await;
    let last = rig.state.lines.len() - 1;
    assert_eq!(rig.state.redo_line_blocked(last), Some(PICTURE_LOADED));
    assert_eq!(rig.state.resume_blocked(), Some(PICTURE_LOADED));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_being_made_refuses_send_with_the_reason() {
    let slow = FakeEngine::new().step_delay(Duration::from_millis(200));
    let mut rig = rig(slow).await;
    rig.state.image.input = "a fox".into();
    let action = Action::Image(ImageAction::Send);
    rig.window.perform(&mut rig.state, action);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Working
    })
    .await;
    rig.state.input = "hello".into();
    assert!(rig.state.submit().is_none());
    assert_eq!(rig.state.input, "hello");
    assert_eq!(
        rig.state.chat_send_blocked().as_deref(),
        Some(PICTURE_RUNNING)
    );
    // The picture was not cancelled.
    assert_eq!(rig.images().status().state, State::Working);
    rig.images().stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn with_nothing_loaded_the_message_is_sent_at_once() {
    let mut rig = rig(FakeEngine::new()).await;
    assert!(rig.send("hello"));
    assert!(rig.state.streaming.is_some());
    assert!(rig.state.input.is_empty());
}
