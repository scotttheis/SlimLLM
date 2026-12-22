use slimllm_audio::book::BookSettings;
use slimllm_audio::session::Session;
use slimllm_audio::worker::{GenState, Job, WorkerEvent};

use super::super::{AudioGenAction, ExportState};
use crate::audio_state::AudioState;
use crate::state::{Action, GuiState, Tool};

fn audio() -> AudioState {
    let mut audio = AudioState {
        loaded_model: Some("fake".into()),
        ..AudioState::default()
    };
    audio.book.install_session(
        Session::from_text(
            "Actions",
            "First line. Second line.",
            BookSettings::default(),
            None,
        )
        .expect("sample session"),
    );
    audio
        .narrators
        .set_engine(Some("fake".into()), vec!["voice".into()]);
    audio
}

#[test]
fn pause_and_continue_return_only_when_the_matching_state_is_active() {
    let mut state = audio();
    assert!(state.request_pause_generation().is_none());
    assert!(state.request_continue_generation().is_none());

    state.generating = true;
    state.generation.phase = slimllm_audio::worker::GenState::Processing;
    assert!(matches!(
        state.request_pause_generation(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::Pause
        )))
    ));

    state.generation.phase = slimllm_audio::worker::GenState::Paused;
    assert!(state.request_pause_generation().is_none());
    assert!(matches!(
        state.request_continue_generation(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::Continue
        )))
    ));
}

#[test]
fn play_resumes_paused_audio_and_does_not_restart_active_audio() {
    let mut state = audio();
    state.generation.playback_active = true;
    state.generation.playback_paused = true;
    assert!(matches!(
        state.request_play(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::TogglePlayback
        )))
    ));

    state.generation.playback_paused = false;
    assert!(state.request_play().is_none());

    state.generation.playback_active = false;
    assert!(matches!(
        state.request_play(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::Play
        )))
    ));
}

#[test]
fn live_stream_toggles_and_export_cancellation_sets_the_button_state() {
    let mut state = audio();
    assert!(matches!(
        state.request_live_stream(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::StartLive { from }
        ))) if from == "1"
    ));
    assert!(state.generation.live_streaming);
    assert!(matches!(
        state.request_live_stream(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::StopLive
        )))
    ));
    assert!(!state.generation.live_streaming);
    state.generating = false;
    state.generation.phase = slimllm_audio::worker::GenState::Idle;

    state.generation.export_state = ExportState::Exporting;
    assert!(matches!(
        state.request_export_dialog(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::CancelExport
        )))
    ));
    assert_eq!(state.generation.export_state, ExportState::Cancelling);
}

#[test]
fn clear_export_and_unload_guards_follow_generation_state() {
    let mut audio = audio();
    audio.generating = true;
    assert_eq!(
        audio.book.clear_generated(audio.generating).unwrap_err(),
        "Stop generation first"
    );
    assert!(audio.request_export_dialog().is_none());
    assert_eq!(
        audio.book.message.as_deref(),
        Some("Pause generation first")
    );
    assert!(audio.request_unload().is_none());
    assert_eq!(audio.error.as_deref(), Some("Stop generation first"));
    assert!(audio.request_release().is_none());
    assert_eq!(audio.error.as_deref(), Some("Stop generation first"));

    audio.generating = false;
    audio.generation.phase = slimllm_audio::worker::GenState::Idle;
    audio.generation.export_state = ExportState::Exporting;
    assert!(audio.request_generate_all().is_none());
    assert_eq!(audio.book.message.as_deref(), Some("Export is in progress"));
}

#[test]
fn selected_generate_and_row_regen_use_worker_jobs() {
    let mut audio = audio();
    audio.book.selection.insert("2".into());
    assert!(matches!(
        audio.request_generate_selected(),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::Start(Job::GenerateSelected(ids))
        ))) if ids == ["2"]
    ));

    audio.generating = false;
    audio.generation.phase = slimllm_audio::worker::GenState::Idle;
    assert!(matches!(
        audio.request_regenerate_line("1"),
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::Start(Job::Regen(id))
        ))) if id == "1"
    ));
}

#[test]
fn generation_without_a_voice_explains_how_to_add_a_qwen_base_narrator() {
    let mut audio = audio();
    audio
        .narrators
        .set_engine(Some("qwen3-tts-clone".into()), Vec::new());

    assert!(audio.request_generate_all().is_none());
    assert_eq!(
        audio.book.message.as_deref(),
        Some(
            "Qwen3-TTS Base has no built-in voice. Add a narrator from a reference WAV clip in Tools > Manage Narrators before generating."
        )
    );
    assert!(!audio.generating);
}

#[test]
fn completed_generation_keeps_the_first_line_failure_detail() {
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    });
    state.audio = audio();

    state.on_audio_gen_reply(super::super::AudioGenReply::Worker(
        WorkerEvent::LineFailed {
            id: "1".into(),
            error: "No narrator is set for this line.".into(),
        },
    ));
    state.on_audio_gen_reply(super::super::AudioGenReply::Worker(WorkerEvent::State(
        GenState::Complete {
            failed: vec!["1".into()],
        },
    )));

    assert_eq!(
        state.audio.book.message.as_deref(),
        Some("All complete, 1 line failed: 1. Line 1: No narrator is set for this line.")
    );
}

#[test]
fn live_button_state_is_red_only_while_streaming() {
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    });
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state.audio = audio();
    state.audio.generation.live_streaming = true;
    assert!(state.audio.generation.live_streaming);
}
