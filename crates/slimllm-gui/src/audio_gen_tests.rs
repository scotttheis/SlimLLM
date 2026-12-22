use std::collections::HashSet;

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::session::Session;
use slimllm_audio::worker::GenState;
use slimllm_core::audio_config::ExportFormat;

use super::{AudioGenAction, AudioGenState, ProgressColor};
use crate::audio_state::{AudioAction, AudioState};
use crate::state::Action;

fn session(count: usize) -> Session {
    let source = (1..=count)
        .map(|number| format!("Line {number}."))
        .collect::<Vec<_>>()
        .join(" ");
    Session::from_text("Five Lines", source, BookSettings::default(), None).expect("sample session")
}

fn ready_audio(count: usize) -> AudioState {
    let mut audio = AudioState {
        loaded_model: Some("fake".into()),
        ..AudioState::default()
    };
    audio.book.install_session(session(count));
    audio
        .narrators
        .set_engine(Some("fake".into()), vec!["alice".into()]);
    audio
}

#[test]
fn pause_and_continue_enable_only_for_the_matching_worker_state() {
    let mut state = AudioGenState::default();

    let idle = state.buttons(false, true, false);
    assert!(!idle.pause);
    assert!(!idle.continue_generation);

    state.apply_worker_state(GenState::Processing);
    let running = state.buttons(false, true, false);
    assert!(running.pause);
    assert!(!running.continue_generation);

    state.apply_worker_state(GenState::Paused);
    let paused = state.buttons(false, true, false);
    assert!(!paused.pause);
    assert!(paused.continue_generation);
}

#[test]
fn progress_text_and_colour_follow_preparing_processing_and_completion() {
    let mut state = AudioGenState::default();
    state.apply_worker_state(GenState::Preparing);
    assert_eq!(state.progress_text(), "Preparing");
    assert_eq!(state.progress_color(), ProgressColor::Preparing);

    state.progress_done = 3;
    state.progress_total = 12;
    state.apply_worker_state(GenState::Processing);
    assert_eq!(state.progress_text(), "Processing 3/12");
    assert_eq!(state.progress_color(), ProgressColor::Processing);

    state.apply_worker_state(GenState::Complete {
        failed: vec!["2".into(), "9".into()],
    });
    assert_eq!(state.progress_text(), "All complete, 2 lines failed: 2, 9");
    assert_eq!(state.progress_color(), ProgressColor::Neutral);
}

#[test]
fn generate_selected_emits_book_order_and_regenerate_all_requires_confirmation() {
    let mut audio = ready_audio(5);
    audio.book.selection = HashSet::from(["5".into(), "2".into()]);

    let selected = audio.request_generate_selected();
    assert!(matches!(
        selected,
        Some(Action::Audio(AudioAction::Gen(AudioGenAction::Start(
            slimllm_audio::worker::Job::GenerateSelected(ids)
        )))) if ids == ["2", "5"]
    ));

    audio.generating = false;
    audio.generation.phase = GenState::Idle;
    assert!(audio.request_regenerate_all().is_none());
    assert!(audio.generation.regenerate_confirmation);
    audio.cancel_regenerate_all();
    assert!(!audio.generation.regenerate_confirmation);
    assert!(
        audio
            .book
            .rows
            .iter()
            .all(|row| row.status == LineStatus::None)
    );

    assert!(audio.request_regenerate_all().is_none());
    let confirmed = audio.confirm_regenerate_all(true);
    assert!(matches!(
        confirmed,
        Some(Action::Audio(AudioAction::Gen(AudioGenAction::Start(
            slimllm_audio::worker::Job::RegenerateAll
        ))))
    ));
}

#[test]
fn missing_model_or_book_is_reported_without_starting_a_worker() {
    let mut no_model = AudioState::default();
    no_model.book.install_session(session(2));
    assert!(no_model.request_generate_all().is_none());
    assert_eq!(
        no_model.book.message.as_deref(),
        Some("Load an Audio model first")
    );

    let mut no_book = AudioState {
        loaded_model: Some("fake".into()),
        ..AudioState::default()
    };
    assert!(no_book.request_generate_all().is_none());
    assert_eq!(no_book.book.message.as_deref(), Some("Open a book first"));
}

#[test]
fn export_without_done_lines_reports_a_plain_message_and_does_not_open_a_dialog() {
    let mut audio = ready_audio(3);

    assert!(audio.request_export_dialog().is_none());

    assert_eq!(
        audio.book.message.as_deref(),
        Some("No generated audio to export")
    );
    assert_eq!(audio.generation.export_state, super::ExportState::Idle);
}

#[test]
fn export_default_name_uses_the_book_name_and_selected_extension() {
    let mut generation = AudioGenState::default();
    assert_eq!(generation.default_export_name("My Book"), "My Book.mp3");

    generation.export_format = ExportFormat::M4b;
    assert_eq!(generation.default_export_name("My Book"), "My Book.m4b");
}
