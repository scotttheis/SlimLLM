use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use slimllm_sound::{FakeOut, PlayEvent};

use super::{backend, make_done, session, state};
use crate::audio_gen::AudioGenAction;

#[test]
fn play_resumes_paused_book_without_restarting_or_disabling_controls() {
    let mut book = session();
    for id in ["1", "2", "3"] {
        make_done(&mut book, id);
    }
    let mut state = state(book);
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_secs(30)));
    let mut backend = backend(output.clone());
    backend.perform(&mut state, AudioGenAction::Play, None);

    let mut started = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while started.is_empty() {
        assert!(Instant::now() < deadline, "playback did not start");
        for reply in backend.poll() {
            if let crate::audio_gen::AudioGenReply::Playback(PlayEvent::LineStarted(id)) = &reply {
                started.push(id.clone());
            }
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }

    backend.perform(&mut state, AudioGenAction::TogglePlayback, None);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !state.audio.generation.playback_paused {
        assert!(Instant::now() < deadline, "playback did not pause");
        output.finish_all();
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(state.audio.generation.playback_active);
    assert!(state.audio.request_stop().is_some());

    let resume = match state
        .audio
        .request_play()
        .expect("Play resumes paused audio")
    {
        crate::state::Action::Audio(crate::audio_state::AudioAction::Gen(action)) => action,
        _ => panic!("Play should request the playback control"),
    };
    assert!(matches!(resume, AudioGenAction::TogglePlayback));
    backend.perform(&mut state, resume, None);
    assert!(state.audio.generation.playback_active);
    assert!(state.audio.request_stop().is_some());
    assert!(state.audio.request_toggle_playback().is_some());
    backend.perform(&mut state, AudioGenAction::Play, None);

    let mut finished = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !finished {
        assert!(Instant::now() < deadline, "resumed playback did not finish");
        output.finish_all();
        for reply in backend.poll() {
            match &reply {
                crate::audio_gen::AudioGenReply::Playback(PlayEvent::LineStarted(id)) => {
                    started.push(id.clone());
                }
                crate::audio_gen::AudioGenReply::Playback(PlayEvent::Finished) => finished = true,
                _ => {}
            }
            state.on_audio_gen_reply(reply);
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(started, ["1", "2", "3"]);
    assert!(!state.audio.generation.playback_active);
}
