use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::fakes::FakeEngine;
use slimllm_audio::narrators::NarratorStore;
use slimllm_audio::session::Session;
use slimllm_audio::worker::{self, GenState, Job, WorkerEvent};
use slimllm_sound::{AudioOut, FakeOut};

use super::AudioGenBackend;
use crate::audio_gen::AudioGenReply;
use crate::audio_state::AudioAction;
use crate::state::{Action, GuiState, Tool};

fn session(count: usize) -> Session {
    let source = (1..=count)
        .map(|number| format!("Line {number} is short."))
        .collect::<Vec<_>>()
        .join(" ");
    Session::from_text("Worker Book", source, BookSettings::default(), None)
        .expect("sample session")
}

fn audio_state(count: usize) -> GuiState {
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state.audio.loaded_model = Some("fake".into());
    state.audio.book.install_session(session(count));
    state
        .audio
        .narrators
        .set_engine(Some("fake".into()), vec!["alice".into()]);
    state
}

fn backend() -> (AudioGenBackend, tempfile::TempDir) {
    let output: Arc<dyn AudioOut> = Arc::new(FakeOut::new());
    let directory = tempfile::tempdir().expect("narrator test directory");
    let mut store = NarratorStore::empty(directory.path());
    store
        .add_from_preset("alice", "fake", "alice")
        .expect("add fake engine preset");
    let mut backend = AudioGenBackend::for_tests(output);
    backend.set_narrator_store(Arc::new(std::sync::RwLock::new(store)));
    (backend, directory)
}

fn start(backend: &mut AudioGenBackend, state: &mut GuiState) {
    let Some(Action::Audio(AudioAction::Gen(action))) = state.audio.request_generate_all() else {
        panic!("Generate All should be enabled");
    };
    backend.perform(
        state,
        action,
        Some(Box::new(
            FakeEngine::new().with_delay(Duration::from_millis(2)),
        )),
    );
}

fn perform_requested_job(
    backend: &mut AudioGenBackend,
    state: &mut GuiState,
    action: Option<Action>,
    engine: Option<Box<dyn slimllm_audio::traits::SpeechEngine>>,
) {
    let Some(Action::Audio(AudioAction::Gen(action))) = action else {
        panic!("the requested generation job should be enabled");
    };
    backend.perform(state, action, engine);
}

fn wait_for_job(
    backend: &mut AudioGenBackend,
    state: &mut GuiState,
) -> (Vec<GenState>, Vec<String>, Vec<String>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut states = Vec::new();
    let mut line_done = Vec::new();
    let mut progress_texts = Vec::new();
    while state.audio.generating && Instant::now() < deadline {
        for reply in backend.poll() {
            if let AudioGenReply::Worker(event) = &reply {
                match event {
                    WorkerEvent::State(phase) => states.push(phase.clone()),
                    WorkerEvent::LineDone { id, .. } => line_done.push(id.clone()),
                    _ => {}
                }
            }
            state.on_audio_gen_reply(reply);
            let text = state.audio.generation.progress_text();
            if !text.is_empty() {
                progress_texts.push(text);
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    for reply in backend.poll() {
        if let AudioGenReply::Worker(event) = &reply {
            match event {
                WorkerEvent::State(phase) => states.push(phase.clone()),
                WorkerEvent::LineDone { id, .. } => line_done.push(id.clone()),
                _ => {}
            }
        }
        state.on_audio_gen_reply(reply);
        let text = state.audio.generation.progress_text();
        if !text.is_empty() {
            progress_texts.push(text);
        }
    }
    assert!(
        !state.audio.generating,
        "worker did not finish before timeout"
    );
    (states, line_done, progress_texts)
}

#[test]
fn fake_engine_generates_all_lines_in_order_and_reports_progress() {
    let mut state = audio_state(5);
    let (mut backend, _directory) = backend();
    start(&mut backend, &mut state);

    let (phases, line_done, progress) = wait_for_job(&mut backend, &mut state);

    assert!(phases.contains(&GenState::Preparing));
    assert!(phases.contains(&GenState::Processing));
    assert!(progress.contains(&"Processing 3/5".into()));
    assert_eq!(line_done, ["1", "2", "3", "4", "5"]);
    assert_eq!(
        phases.last(),
        Some(&GenState::Complete { failed: Vec::new() })
    );
    assert!(
        state
            .audio
            .book
            .rows
            .iter()
            .all(|row| row.status == LineStatus::Done)
    );
    let session = state.audio.book.session_handle().expect("open session");
    let session = session.lock().expect("session lock");
    assert!(
        session
            .book()
            .lines
            .iter()
            .all(|line| line.status == LineStatus::Done)
    );
    assert_eq!(state.audio.book.message.as_deref(), Some("All complete"));
}

#[test]
fn fake_engine_generates_only_selected_rows_then_regens_one_and_all() {
    let mut state = audio_state(5);
    state.audio.book.selection = std::collections::HashSet::from(["4".into(), "2".into()]);
    let (mut backend, _directory) = backend();

    let selected = state.audio.request_generate_selected();
    perform_requested_job(
        &mut backend,
        &mut state,
        selected,
        Some(Box::new(FakeEngine::new())),
    );
    wait_for_job(&mut backend, &mut state);
    assert_eq!(
        state
            .audio
            .book
            .rows
            .iter()
            .map(|row| row.status)
            .collect::<Vec<_>>(),
        [
            LineStatus::None,
            LineStatus::Done,
            LineStatus::None,
            LineStatus::Done,
            LineStatus::None,
        ]
    );

    let regen = state.audio.request_regenerate_line("3");
    perform_requested_job(&mut backend, &mut state, regen, None);
    wait_for_job(&mut backend, &mut state);
    assert_eq!(state.audio.book.rows[2].status, LineStatus::Done);
    assert_eq!(state.audio.book.rows[0].status, LineStatus::None);
    assert_eq!(state.audio.book.rows[1].status, LineStatus::Done);
    assert_eq!(state.audio.book.rows[3].status, LineStatus::Done);
    assert_eq!(state.audio.book.rows[4].status, LineStatus::None);

    assert!(state.audio.request_regenerate_all().is_none());
    assert!(state.audio.generation.regenerate_confirmation);
    let all = state.audio.confirm_regenerate_all(true);
    assert!(matches!(
        &all,
        Some(Action::Audio(AudioAction::Gen(
            crate::audio_gen::AudioGenAction::Start(Job::RegenerateAll)
        )))
    ));
    perform_requested_job(&mut backend, &mut state, all, None);
    wait_for_job(&mut backend, &mut state);
    assert!(
        state
            .audio
            .book
            .rows
            .iter()
            .all(|row| row.status == LineStatus::Done)
    );
}

#[test]
fn fake_engine_failure_reports_the_worker_completion_message_and_line_number() {
    let mut state = audio_state(5);
    let (mut backend, _directory) = backend();
    let all = state.audio.request_generate_all();
    perform_requested_job(
        &mut backend,
        &mut state,
        all,
        Some(Box::new(FakeEngine::new().failing_on("Line 3 is short."))),
    );

    let (phases, _, _) = wait_for_job(&mut backend, &mut state);
    assert_eq!(state.audio.book.rows[2].status, LineStatus::Failed);
    assert_eq!(state.audio.book.rows[1].status, LineStatus::Done);
    assert_eq!(state.audio.book.rows[3].status, LineStatus::Done);
    let expected = worker::complete_message(&["3".into()]);
    let message = state.audio.book.message.as_deref().unwrap_or_default();
    assert!(message.starts_with(&expected));
    assert!(message.contains("Line 3:"));
    assert!(message.contains("fake engine was told to fail"));
    assert!(phases.contains(&GenState::Complete {
        failed: vec!["3".into()]
    }));
}

#[test]
fn fake_engine_generation_can_pause_and_continue() {
    let mut state = audio_state(10);
    let (mut backend, _directory) = backend();
    let all = state.audio.request_generate_all();
    perform_requested_job(
        &mut backend,
        &mut state,
        all,
        Some(Box::new(
            FakeEngine::new().with_delay(Duration::from_millis(5)),
        )),
    );
    let pause = state.audio.request_pause_generation();
    perform_requested_job(&mut backend, &mut state, pause, None);

    let deadline = Instant::now() + Duration::from_secs(3);
    while !matches!(state.audio.generation.phase, GenState::Paused) && Instant::now() < deadline {
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(state.audio.generation.phase, GenState::Paused));
    assert!(state.audio.generating);
    let paused = state.audio.generation.buttons(false, true, false);
    assert!(!paused.pause);
    assert!(paused.continue_generation);

    let continue_job = state.audio.request_continue_generation();
    perform_requested_job(&mut backend, &mut state, continue_job, None);
    let (phases, _, _) = wait_for_job(&mut backend, &mut state);
    assert_eq!(
        phases.last(),
        Some(&GenState::Complete { failed: Vec::new() })
    );
    assert!(!state.audio.generating);
}

#[test]
fn a_newly_opened_book_gets_the_engine_and_not_the_old_book() {
    let mut state = audio_state(2);
    let (mut backend, _directory) = backend();
    start(&mut backend, &mut state);
    wait_for_job(&mut backend, &mut state);
    let first = state.audio.book.session_handle().expect("first book");

    state.audio.book.install_session(session(3));
    let action = state.audio.request_generate_all();
    // The engine stays with the existing worker, so none is passed in.
    perform_requested_job(&mut backend, &mut state, action, None);
    let (_, line_done, _) = wait_for_job(&mut backend, &mut state);

    assert_eq!(line_done, ["1", "2", "3"], "the open book was generated");
    let second = state.audio.book.session_handle().expect("second book");
    assert!(!Arc::ptr_eq(&first, &second));
    let second = second.lock().expect("session lock");
    assert!(
        second
            .book()
            .lines
            .iter()
            .all(|line| line.status == LineStatus::Done)
    );
}

#[test]
fn a_book_import_that_finishes_during_generation_does_not_replace_the_book() {
    let mut state = audio_state(2);
    let before = state.audio.book.session_handle().expect("open book");
    state.audio.generating = true;
    state.on_audio_book_reply(crate::audio_book::BookReply::ImportFinished(Ok(session(1))));
    let after = state.audio.book.session_handle().expect("open book");
    assert!(Arc::ptr_eq(&before, &after));
    let message = state.audio.book.message.clone().unwrap_or_default();
    assert!(message.contains("Stop generation first"), "{message}");
}
