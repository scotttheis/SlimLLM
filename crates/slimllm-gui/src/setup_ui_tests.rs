use eframe::egui;
use slimllm_core::setup::{AudioGpuStatus, CudaSource, EngineSource, SetupStatus, Stage, Step};

use super::*;
use crate::state::Action;
use crate::view::tests::{frame, pointer, sized, state};

fn status(engine: EngineSource, models_found: usize) -> SetupStatus {
    SetupStatus {
        engine,
        engine_program: None,
        engine_release: "b12069".into(),
        engine_download_bytes: if engine == EngineSource::Missing {
            678_295_351
        } else {
            0
        },
        engine_download_available: true,
        runtime_missing: Vec::new(),
        audio_gpu: AudioGpuStatus {
            source: CudaSource::Found,
            version: "12.6.0".into(),
            missing: Vec::new(),
            download_bytes: 0,
            download_available: true,
        },
        models_dir: "models".into(),
        models_found,
        needs_setup: engine == EngineSource::Missing || models_found == 0,
    }
}

fn ready(engine: EngineSource, models_found: usize, vram: Option<u64>) -> SetupUi {
    let mut ui = SetupUi {
        available: true,
        ..SetupUi::default()
    };
    ui.on_reply(SetupReply::Status(
        Box::new(status(engine, models_found)),
        vram,
    ));
    ui
}

#[test]
fn it_shows_only_while_the_engine_is_missing() {
    assert!(!SetupUi::default().shown(), "nothing known yet");
    assert!(!ready(EngineSource::Installed, 2, None).shown());
    assert!(
        !ready(EngineSource::Installed, 0, None).shown(),
        "no model is not the panel's business"
    );
    assert!(!ready(EngineSource::Config, 0, None).shown());
    assert!(ready(EngineSource::Missing, 2, None).shown());
    let mut runtime = ready(EngineSource::Installed, 2, None);
    runtime.status.as_mut().unwrap().runtime_missing = vec!["vcruntime140.dll".into()];
    assert!(runtime.shown(), "the Visual C++ message still shows");
    let mut hidden = ready(EngineSource::Missing, 0, None);
    hidden.hidden = true;
    assert!(!hidden.shown(), "Not now");
    let mut remote = ready(EngineSource::Missing, 0, None);
    remote.available = false;
    assert!(
        !remote.shown(),
        "an engine on another PC is not ours to install"
    );
}

#[test]
fn the_download_is_the_engine_only() {
    let missing = ready(EngineSource::Missing, 0, Some(24576));
    assert_eq!(missing.download_bytes(), 678_295_351);
    assert_eq!(missing.start_action(), Some(SetupAction::Start));
    // A missing model adds nothing to it.
    assert_eq!(
        ready(EngineSource::Installed, 0, Some(12288)).start_action(),
        None
    );
    assert_eq!(ready(EngineSource::Config, 1, None).start_action(), None);
}

#[test]
fn a_finished_download_clears_progress_and_explains_a_stop() {
    let mut ui = ready(EngineSource::Missing, 0, None);
    ui.started();
    ui.on_reply(SetupReply::Step(Step {
        stage: Stage::Engine,
        progress: Default::default(),
    }));
    assert!(ui.running && ui.step.is_some());
    ui.on_reply(SetupReply::Finished(Err(None)));
    assert!(!ui.running && ui.step.is_none());
    assert!(ui.error.as_deref().unwrap().contains("carry on"));
    ui.started();
    assert_eq!(ui.error, None);
    ui.on_reply(SetupReply::Finished(Err(Some(
        "The download stopped: x".into(),
    ))));
    assert_eq!(ui.error.as_deref(), Some("The download stopped: x"));
    ui.started();
    ui.on_reply(SetupReply::Finished(Ok(())));
    assert_eq!(ui.error, None);
}

#[test]
fn the_panel_replaces_the_engine_failure_and_download_asks_for_the_engine() {
    let ctx = egui::Context::default();
    let mut gui = state();
    gui.setup = ready(EngineSource::Missing, 0, Some(8192));
    gui.engine.failure = Some("Could not start the engine: not found".into());
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    let button = ctx
        .read_response(crate::view_setup::download_id())
        .expect("Download button shown");
    assert!(
        ctx.read_response(crate::view_engine::retry_id()).is_none(),
        "the engine failure would only repeat that the engine is missing"
    );
    let at = button.rect.center();
    frame(&ctx, &mut gui, pointer(at, None));
    frame(&ctx, &mut gui, pointer(at, Some(true)));
    let actions = frame(&ctx, &mut gui, pointer(at, Some(false)));
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Setup(SetupAction::Start))),
        "{actions:?}"
    );
    assert!(gui.setup.running, "progress shows at once");
    // While it runs there is no Download button, only progress and Cancel.
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    assert!(
        ctx.read_response(crate::view_setup::download_id())
            .is_none()
    );
}

#[test]
fn not_now_dismisses_both_setup_and_the_missing_engine_retry() {
    let ctx = egui::Context::default();
    let mut gui = state();
    gui.setup = ready(EngineSource::Missing, 0, None);
    gui.engine.failure = Some("Could not start the engine: not found".into());
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(crate::view_setup::dismiss_id())
        .expect("Not now shown")
        .rect
        .center();
    frame(&ctx, &mut gui, pointer(at, None));
    frame(&ctx, &mut gui, pointer(at, Some(true)));
    let actions = frame(&ctx, &mut gui, pointer(at, Some(false)));
    assert!(gui.setup.hidden);
    assert!(!gui.setup.shown());
    assert!(actions.is_empty(), "{actions:?}");
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    assert!(
        ctx.read_response(crate::view_setup::download_id())
            .is_none()
    );
    assert!(ctx.read_response(crate::view_engine::retry_id()).is_none());
}

/// Task 18.5: with GPU chosen in Audio and NVIDIA's libraries missing, the Audio card offers
/// the download; the click asks for that job only, and the first-run panel stays away.
#[test]
fn audio_offers_the_gpu_libraries_only_while_gpu_is_chosen_and_they_are_missing() {
    use slimllm_audio::traits::{Device, ModelEntry};
    let ctx = egui::Context::default();
    let mut gui = state();
    gui.audio.enabled = true;
    gui.audio.models.push(ModelEntry {
        id: "kokoro".into(),
        engine: "kokoro".into(),
        dir: std::path::PathBuf::new(),
        approx_vram_mb: 2_000,
    });
    gui.audio.select_model("kokoro");
    gui.select_tool(crate::state::Tool::Audio);
    let mut missing = status(EngineSource::Installed, 1);
    missing.audio_gpu.source = CudaSource::Missing;
    missing.audio_gpu.missing = vec!["cublas64_12.dll".into()];
    missing.audio_gpu.download_bytes = 459_116_704;
    gui.setup.available = true;
    gui.setup
        .on_reply(SetupReply::Status(Box::new(missing), None));
    assert_eq!(gui.setup.audio_gpu_offer(), Some(459_116_704));

    gui.audio.device = Device::Cpu;
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    let offer = crate::audio_side::gpu::download_id();
    assert!(
        ctx.read_response(offer).is_none(),
        "not offered for the CPU"
    );

    gui.audio.device = Device::Gpu;
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    let button = ctx.read_response(offer).expect("offered for the GPU");
    let at = button.rect.center();
    frame(&ctx, &mut gui, pointer(at, None));
    frame(&ctx, &mut gui, pointer(at, Some(true)));
    let actions = frame(&ctx, &mut gui, pointer(at, Some(false)));
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Setup(SetupAction::AudioGpu))),
        "{actions:?}"
    );
    assert!(gui.setup.running && gui.setup.audio_gpu_job);
    assert!(!gui.setup.shown(), "progress belongs to the Audio card");
    for _ in 0..2 {
        frame(&ctx, &mut gui, sized(1200.0, 800.0));
    }
    assert!(
        ctx.read_response(offer).is_none(),
        "progress replaces the button"
    );
    // A failed Audio download shows in the Audio card, not as a first-run panel.
    gui.setup.on_reply(SetupReply::Finished(Err(Some(
        "The download stopped: x".into(),
    ))));
    assert!(!gui.setup.shown());
}
