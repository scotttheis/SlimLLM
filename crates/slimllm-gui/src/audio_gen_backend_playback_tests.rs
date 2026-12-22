use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use slimllm_audio::book::BookSettings;
use slimllm_audio::fakes::FakeEngine;
use slimllm_audio::session::Session;
use slimllm_audio::worker::WorkerEvent;
use slimllm_sound::wav::write_wav;
use slimllm_sound::{AudioOut, FakeOut, PlayEvent};

use super::super::AudioGenBackend;
use crate::audio_gen::AudioGenAction;
use crate::state::{Action, GuiState, Tool};

#[path = "audio_gen_backend_playback_along_tests.rs"]
mod along_tests;
#[path = "audio_gen_backend_playback_resume_tests.rs"]
mod resume_tests;

fn session() -> Session {
    Session::from_text(
        "Playback Book",
        "First line. Second line. Third line.",
        BookSettings::default(),
        None,
    )
    .expect("sample session")
}

fn make_done(session: &mut Session, id: &str) {
    let path = session.audio_path(id).expect("audio path");
    fs::create_dir_all(path.parent().expect("audio parent")).expect("audio folder");
    write_wav(&path, 24_000, &vec![0.1; 24_000]).expect("audio file");
    session
        .record_line_done(id, Some("alice".into()), "fake".into(), 1.0)
        .expect("record completed audio");
}

fn state(session: Session) -> GuiState {
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state.audio.book.install_session(session);
    state
        .audio
        .narrators
        .set_engine(Some("fake".into()), vec!["alice".into()]);
    state
}

fn backend(output: Arc<dyn AudioOut>) -> AudioGenBackend {
    AudioGenBackend::for_tests(output)
}

fn collect_until(
    backend: &mut AudioGenBackend,
    state: &mut GuiState,
    output: &FakeOut,
    done: impl Fn(&[String]) -> bool,
) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut started = Vec::new();
    while Instant::now() < deadline && !done(&started) {
        for reply in backend.poll() {
            if let crate::audio_gen::AudioGenReply::Playback(PlayEvent::LineStarted(id)) = &reply {
                started.push(id.clone());
            }
            state.on_audio_gen_reply(reply);
        }
        output.finish_all();
        thread::sleep(Duration::from_millis(1));
    }
    started
}

#[test]
fn play_uses_selection_or_all_done_lines_in_book_order() {
    let mut book = session();
    for id in ["1", "2", "3"] {
        make_done(&mut book, id);
    }
    let mut state = state(book);
    state.audio.book.selection.insert("2".into());
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(1)));
    let mut backend = backend(output.clone());

    backend.perform(&mut state, AudioGenAction::Play, None);
    assert_eq!(
        collect_until(&mut backend, &mut state, &output, |ids| ids.len() == 1),
        ["2"]
    );

    backend.perform(&mut state, AudioGenAction::Stop, None);
    state.audio.book.selection.clear();
    backend.perform(&mut state, AudioGenAction::Play, None);
    assert_eq!(
        collect_until(&mut backend, &mut state, &output, |ids| ids.len() == 3),
        ["1", "2", "3"]
    );
}

#[test]
fn play_without_done_audio_and_missing_files_report_on_the_message_line() {
    let mut no_audio = state(session());
    let output = Arc::new(FakeOut::new());
    let mut backend = backend(output.clone());
    backend.perform(&mut no_audio, AudioGenAction::Play, None);
    assert_eq!(
        no_audio.audio.book.message.as_deref(),
        Some("No generated audio to play")
    );

    let mut book = session();
    make_done(&mut book, "2");
    let missing = book.audio_path("2").expect("audio path");
    let mut missing_state = state(book);
    fs::remove_file(missing).expect("remove sample wav");
    backend.perform(&mut missing_state, AudioGenAction::Play, None);
    let deadline = Instant::now() + Duration::from_secs(3);
    while missing_state.audio.book.message.is_none() && Instant::now() < deadline {
        for reply in backend.poll() {
            missing_state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        missing_state
            .audio
            .book
            .message
            .as_deref()
            .is_some_and(|message| message.starts_with("Line 2:"))
    );
}

#[test]
fn fake_output_supports_pause_resume_and_stop() {
    let mut book = session();
    make_done(&mut book, "1");
    let mut state = state(book);
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_secs(30)));
    let mut backend = backend(output.clone());
    backend.perform(&mut state, AudioGenAction::Play, None);

    let deadline = Instant::now() + Duration::from_secs(10);
    while output.played_chunks().is_empty() && Instant::now() < deadline {
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!output.played_chunks().is_empty());

    backend.perform(&mut state, AudioGenAction::TogglePlayback, None);
    let pause_deadline = Instant::now() + Duration::from_secs(10);
    while !state.audio.generation.playback_paused && Instant::now() < pause_deadline {
        // The player pauses once the queued audio has played. It may queue one more 30 s
        // chunk before it reads the pause, so finishing the queue once is not enough.
        output.finish_all();
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(state.audio.generation.playback_paused);
    // 15.4: nothing changes while paused, so the window stops redrawing for it.
    assert_eq!(backend.repaint_after(), None, "polling while paused");

    backend.perform(&mut state, AudioGenAction::TogglePlayback, None);
    assert!(backend.repaint_after().is_some(), "resume polls again");
    let resume_deadline = Instant::now() + Duration::from_secs(10);
    while state.audio.generation.playback_paused && Instant::now() < resume_deadline {
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!state.audio.generation.playback_paused);

    backend.perform(&mut state, AudioGenAction::Stop, None);
    assert!(!state.audio.generation.playback_active);
    assert!(output.stop_count() > 0);
}

/// 15.5: Stop paused the live player and kept it, so a later Live Stream first played what it
/// still held from the stopped one: the rest of the line it was on and the next line waiting.
#[test]
fn a_new_live_stream_does_not_play_lines_left_from_the_stopped_one() {
    let book = Session::from_text(
        "Live Book",
        "One. Two. Three. Four. Five. Six.",
        BookSettings::default(),
        None,
    )
    .expect("sample session");
    let mut state = state(book);
    state.audio.loaded_model = Some("fake".into());
    // Long chunks: the first line stays playing while the worker queues the next one.
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_secs(30)));
    let mut backend = backend(output.clone());
    let directory = tempfile::tempdir().expect("narrator folder");
    let mut store = slimllm_audio::narrators::NarratorStore::empty(directory.path());
    store
        .add_from_preset("alice", "fake", "alice")
        .expect("fake narrator");
    backend.set_narrator_store(Arc::new(std::sync::RwLock::new(store)));
    let start = |state: &mut GuiState| match state.audio.request_live_stream() {
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(action))) => action,
        _ => panic!("live stream should be available"),
    };

    let action = start(&mut state);
    assert!(backend.prepare(&mut state, &action));
    backend.perform(&mut state, action, Some(Box::new(FakeEngine::new())));
    let (mut playing_one, mut handed_two) = (false, false);
    let deadline = Instant::now() + Duration::from_secs(10);
    // Line 1 is playing and line 2 was handed to the live player, which still holds it (the
    // worker only starts line 3 once line 2 is delivered).
    while !(playing_one && handed_two) {
        assert!(Instant::now() < deadline, "first stream did not get going");
        for reply in backend.poll() {
            match &reply {
                crate::audio_gen::AudioGenReply::Playback(PlayEvent::LineStarted(id)) => {
                    playing_one |= id == "1";
                }
                crate::audio_gen::AudioGenReply::Worker(WorkerEvent::LineStarted(id)) => {
                    handed_two |= id == "3";
                }
                _ => {}
            }
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }

    let stop = start(&mut state);
    backend.perform(&mut state, stop, None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.audio.generating {
        assert!(Instant::now() < deadline, "stop did not finish");
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }

    state.audio.book.selection.clear();
    state.audio.book.selection.insert("5".into());
    let again = start(&mut state);
    assert!(backend.prepare(&mut state, &again));
    backend.perform(&mut state, again, None);
    let mut restarted = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while restarted.is_empty() {
        assert!(Instant::now() < deadline, "second stream played nothing");
        output.finish_all();
        for reply in backend.poll() {
            if let crate::audio_gen::AudioGenReply::Playback(PlayEvent::LineStarted(id)) = &reply {
                restarted.push(id.clone());
            }
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(restarted[0], "5", "the new stream began with a stale line");
    let stop = start(&mut state);
    backend.perform(&mut state, stop, None);
}

#[test]
fn live_stream_state_turns_off_after_worker_stop() {
    let mut state = state(session());
    state.audio.loaded_model = Some("fake".into());
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_secs(1)));
    let mut backend = backend(output);
    let action = match state.audio.request_live_stream() {
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(action))) => action,
        _ => panic!("live stream should be available"),
    };
    assert!(backend.prepare(&mut state, &action));
    backend.perform(
        &mut state,
        action,
        Some(Box::new(
            FakeEngine::new().with_delay(Duration::from_millis(10)),
        )),
    );
    assert!(state.audio.generation.live_streaming);

    let stop = state.audio.request_live_stream();
    assert!(matches!(
        stop,
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(
            AudioGenAction::StopLive
        )))
    ));
    backend.perform(&mut state, AudioGenAction::StopLive, None);

    let deadline = Instant::now() + Duration::from_secs(3);
    while state.audio.generating && Instant::now() < deadline {
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!state.audio.generation.live_streaming);
    assert!(!state.audio.generating);
    // 15.5: Stop ends the live player instead of pausing it for later.
    assert!(backend.live_player.is_none(), "live player kept after Stop");
    assert_eq!(backend.repaint_after(), None);
}

/// 15.5: a live job that ends by itself left its player waiting for more lines (100 wake-ups
/// a second) until the next stream or unload; it now plays out, reports Finished and ends.
#[test]
fn a_finished_live_stream_plays_out_and_ends_its_player() {
    let mut state = state(session());
    state.audio.loaded_model = Some("fake".into());
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(1)));
    let mut backend = backend(output);
    let directory = tempfile::tempdir().expect("narrator folder");
    let mut store = slimllm_audio::narrators::NarratorStore::empty(directory.path());
    store
        .add_from_preset("alice", "fake", "alice")
        .expect("fake narrator");
    backend.set_narrator_store(Arc::new(std::sync::RwLock::new(store)));
    let action = match state.audio.request_live_stream() {
        Some(Action::Audio(crate::audio_state::AudioAction::Gen(action))) => action,
        _ => panic!("live stream should be available"),
    };
    assert!(backend.prepare(&mut state, &action));
    backend.perform(&mut state, action, Some(Box::new(FakeEngine::new())));

    let mut finished_lines = 0;
    let mut finished = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !finished {
        assert!(Instant::now() < deadline, "the live stream did not finish");
        assert!(
            backend.repaint_after().is_some(),
            "stopped polling before the end"
        );
        for reply in backend.poll() {
            match &reply {
                crate::audio_gen::AudioGenReply::Playback(PlayEvent::LineFinished(_)) => {
                    finished_lines += 1;
                }
                crate::audio_gen::AudioGenReply::Playback(PlayEvent::Finished) => finished = true,
                _ => {}
            }
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(finished_lines, 3, "every line plays before Finished");
    assert!(backend.live_player.is_none(), "finished live player kept");
    assert_eq!(backend.repaint_after(), None);
    assert!(!state.audio.generation.playback_active);
}
