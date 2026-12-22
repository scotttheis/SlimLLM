//! Play while the book is still being generated.

use super::*;
use slimllm_audio::worker::Job;

fn generating(job: Job) -> (GuiState, AudioGenBackend, Arc<FakeOut>) {
    let mut state = state(session());
    state.audio.loaded_model = Some("fake".into());
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(1)));
    let mut backend = backend(output.clone());
    let engine = FakeEngine::new().with_delay(Duration::from_millis(40));
    state.audio.generating = true;
    backend.perform(
        &mut state,
        AudioGenAction::Start(job),
        Some(Box::new(engine)),
    );
    (state, backend, output)
}

fn wait_for_one_line(backend: &mut AudioGenBackend, state: &mut GuiState) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let done = |state: &GuiState| {
        let mut rows = state.audio.book.rows.iter();
        rows.any(|row| row.status == slimllm_audio::book::LineStatus::Done)
    };
    while !done(state) && Instant::now() < deadline {
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(done(state));
}

#[test]
fn play_continues_with_the_lines_that_finish_later_and_then_ends() {
    let (mut state, mut backend, output) = generating(Job::GenerateAll);
    wait_for_one_line(&mut backend, &mut state);
    assert!(backend.worker_busy(), "the other lines are still to come");
    // One selected line does not narrow it: the running job decides what plays.
    state.audio.book.selection.insert("1".into());
    backend.perform(&mut state, AudioGenAction::Play, None);
    assert!(state.audio.generation.playback_active);
    assert_eq!(
        collect_until(&mut backend, &mut state, &output, |ids| ids.len() == 3),
        ["1", "2", "3"]
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while state.audio.generation.playback_active && Instant::now() < deadline {
        collect_until(&mut backend, &mut state, &output, |_| true);
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        output.finish_all();
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!state.audio.generation.playback_active, "playback ends");
    assert!(!state.audio.generating);
}

#[test]
fn play_during_a_selected_job_plays_only_that_jobs_lines() {
    let (mut state, mut backend, output) =
        generating(Job::GenerateSelected(vec!["2".into(), "3".into()]));
    backend.perform(&mut state, AudioGenAction::Play, None);
    assert_eq!(state.audio.book.message, None);
    assert_eq!(
        collect_until(&mut backend, &mut state, &output, |ids| ids.len() == 2),
        ["2", "3"]
    );
}

#[test]
fn stop_ends_playback_that_waits_for_a_line() {
    let (mut state, mut backend, output) = generating(Job::GenerateAll);
    backend.perform(&mut state, AudioGenAction::Play, None);
    backend.perform(&mut state, AudioGenAction::Stop, None);
    assert!(!state.audio.generation.playback_active);
    let deadline = Instant::now() + Duration::from_secs(3);
    while backend.worker_busy() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    let late = collect_until(&mut backend, &mut state, &output, |_| false);
    assert!(late.is_empty(), "{late:?}");
}
