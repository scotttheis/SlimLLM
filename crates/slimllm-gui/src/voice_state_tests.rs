//! Headless tests for the Voice section (8.28) and the hands-free conversation (8.29): the state
//! queues commands for the runtime, so a plain command list stands in for it.

use std::sync::Arc;

use slimllm_core::chat::{Finish, StreamEvent};
use slimllm_mcp::toolloop::{LoopEvent, PendingCall};
use slimllm_voice::fakes::FakeFactory;
use slimllm_voice::runtime::{PauseReason, VoiceEvent, VoiceState};

use super::*;
use crate::prefs::Prefs;
use crate::state::{Reply, Role};
use crate::view::tests::state;
use crate::voice_backend::{VoiceBackend, VoiceOptions};

fn voice_state() -> GuiState {
    let mut state = state();
    state.voice.available = true;
    state
}

fn running() -> GuiState {
    let mut state = voice_state();
    state.voice.set_on(true);
    state.on_voice_event(VoiceEvent::State(VoiceState::Ready));
    state.voice.take_commands();
    state
}

fn listening() -> GuiState {
    let mut state = running();
    state.on_voice_event(VoiceEvent::State(VoiceState::Listening));
    state
}

fn content(text: &str) -> Reply {
    Reply::Event(StreamEvent::Content(text.into()))
}

fn done() -> Reply {
    Reply::Event(StreamEvent::Done(Finish {
        finish_reason: Some("stop".into()),
        tokens_per_sec: None,
    }))
}

fn ask(state: &mut GuiState, text: &str) -> u64 {
    state.input = text.into();
    match state.submit() {
        Some(Action::Send(out)) => out.id,
        other => panic!("expected Send, got {other:?}"),
    }
}

fn deltas(commands: &[VoiceCommand]) -> Vec<(u64, String)> {
    commands
        .iter()
        .filter_map(|c| match c {
            VoiceCommand::Delta { request, text } => Some((*request, text.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn on_goes_loading_then_ready_and_off_clears_the_state() {
    let mut state = voice_state();
    assert!(state.voice.ui.is_none(), "None while off");
    state.voice.set_on(true);
    assert_eq!(state.voice.ui.as_ref().unwrap().state, VoiceState::Loading);
    assert_eq!(state.voice.take_commands(), vec![VoiceCommand::Start]);
    state.on_voice_event(VoiceEvent::State(VoiceState::Ready));
    assert_eq!(state.voice.ui.as_ref().unwrap().state, VoiceState::Ready);
    state.voice.set_on(false);
    assert!(state.voice.ui.is_none());
    assert_eq!(state.voice.take_commands(), vec![VoiceCommand::Stop]);
}

#[test]
fn the_switch_does_nothing_when_voice_is_not_available() {
    let mut state = state();
    state.voice.set_on(true);
    assert!(state.voice.ui.is_none());
    assert!(state.voice.take_commands().is_empty());
}

#[test]
fn toggles_are_disabled_while_loading_and_work_afterwards() {
    let mut state = voice_state();
    state.voice.set_on(true);
    state.voice.take_commands();
    assert!(!state.voice.toggles_enabled());
    state.voice.set_listen(false);
    assert!(
        state.voice.take_commands().is_empty(),
        "ignored while loading"
    );
    state.on_voice_event(VoiceEvent::State(VoiceState::Ready));
    assert!(state.voice.toggles_enabled());
    state.voice.set_speak(false);
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::SetSpeak(false)]
    );
}

#[test]
fn a_startup_error_stays_visible_after_the_runtime_stops() {
    let mut state = voice_state();
    state.voice.set_on(true);
    state.on_voice_event(VoiceEvent::State(VoiceState::Error("no microphone".into())));
    state.on_voice_event(VoiceEvent::Error("no microphone".into()));
    let shown = state.voice.ui.clone().unwrap();
    assert!(state_line(&shown.state).contains("no microphone"));
    assert_eq!(shown.error.as_deref(), Some("no microphone"));
    state.on_voice_event(VoiceEvent::State(VoiceState::Off));
    let shown = state
        .voice
        .ui
        .as_ref()
        .expect("the failure remains visible");
    assert!(state.voice.is_on(), "the switch stays on until dismissed");
    assert!(matches!(&shown.state, VoiceState::Error(_)));
    assert!(!state.voice.toggles_enabled());
}

#[test]
fn the_picked_voice_is_saved_and_used_by_preview() {
    let mut state = running();
    state.voice.set_voice("FemaleWoman01");
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::SetVoice("FemaleWoman01".into())]
    );
    state.voice_preview();
    let commands = state.voice.take_commands();
    assert_eq!(commands[0], VoiceCommand::SetVoice("FemaleWoman01".into()));
    assert_eq!(deltas(&commands).len(), 1);
    assert_eq!(deltas(&commands)[0].1, PREVIEW_TEXT);
    assert!(matches!(commands[2], VoiceCommand::EndAnswer(_)));
    // Saved in gui_settings.json and restored.
    let dir = tempfile::tempdir().unwrap();
    Prefs::capture(&state, &eframe::egui::Context::default()).save(dir.path());
    let mut restored = voice_state();
    Prefs::load(dir.path()).apply(&mut restored, &eframe::egui::Context::default());
    assert_eq!(restored.voice.prefs.voice, "FemaleWoman01");
}

#[test]
fn preview_needs_speak_on() {
    let mut state = running();
    state.voice.set_speak(false);
    state.voice.take_commands();
    state.voice_preview();
    assert!(state.voice.take_commands().is_empty());
}

#[test]
fn a_heard_sentence_is_sent_when_auto_send_is_on() {
    let mut state = listening();
    let action = state.on_voice_event(VoiceEvent::Transcript("what time is it".into()));
    match action {
        Some(Action::Send(out)) => {
            let last = out.request.messages.last().unwrap();
            assert_eq!(last.content.as_str(), "what time is it");
        }
        other => panic!("expected Send, got {other:?}"),
    }
    assert!(state.input.is_empty());
    assert!(
        state
            .lines
            .iter()
            .any(|l| l.role == Role::User && l.text == "what time is it")
    );
}

#[test]
fn with_auto_send_off_the_text_goes_after_what_is_typed() {
    let mut state = listening();
    state.voice.set_auto_send(false);
    assert!(
        state
            .on_voice_event(VoiceEvent::Transcript("hello there".into()))
            .is_none()
    );
    assert_eq!(state.input, "hello there");
    state.input = "Please note:".into();
    assert!(
        state
            .on_voice_event(VoiceEvent::Transcript("it is raining".into()))
            .is_none()
    );
    assert_eq!(state.input, "Please note: it is raining");
}

#[test]
fn answer_text_goes_to_the_speaker_sentence_by_sentence_before_the_stream_ends() {
    let mut state = listening();
    let id = ask(&mut state, "tell me something");
    state.voice.take_commands();
    state.on_reply(id, content("The first sentence is here. "));
    state.on_reply(id, content("And the second one follows."));
    let early = state.voice.take_commands();
    assert_eq!(
        deltas(&early),
        vec![
            (id, "The first sentence is here. ".to_string()),
            (id, "And the second one follows.".to_string())
        ],
        "spoken while the stream is still open"
    );
    assert!(state.streaming.is_some());
    state.on_reply(id, done());
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::EndAnswer(id)]
    );
}

#[test]
fn nothing_is_spoken_when_speak_is_off() {
    let mut state = listening();
    state.voice.set_speak(false);
    let id = ask(&mut state, "hi");
    state.voice.take_commands();
    state.on_reply(id, content("Some answer text that stays silent."));
    state.on_reply(id, done());
    assert!(state.voice.take_commands().is_empty());
}

#[test]
fn tool_blocks_and_results_are_never_spoken() {
    let mut state = listening();
    let id = ask(&mut state, "use a tool");
    state.voice.take_commands();
    let call = PendingCall {
        id: "c1".into(),
        name: "files__read".into(),
        arguments: "{\"path\":\"secret\"}".into(),
    };
    state.on_reply(id, Reply::Loop(LoopEvent::CallStarted(call.clone())));
    state.on_reply(
        id,
        Reply::Loop(LoopEvent::CallFinished {
            call,
            text: "TOOL RESULT TEXT".into(),
            is_error: false,
            elapsed: std::time::Duration::from_millis(5),
        }),
    );
    assert!(deltas(&state.voice.take_commands()).is_empty());
    state.on_reply(
        id,
        Reply::Loop(LoopEvent::Content("Here is what I found.".into())),
    );
    assert_eq!(deltas(&state.voice.take_commands()).len(), 1);
}

#[test]
fn stop_and_esc_stop_the_answer_and_the_speech_even_after_the_answer_ended() {
    let mut state = listening();
    let id = ask(&mut state, "talk");
    state.on_reply(id, content("A long answer that is being read out loud."));
    state.on_reply(id, done());
    state.voice.take_commands();
    state.on_voice_event(VoiceEvent::State(VoiceState::Speaking));
    assert!(state.stop().is_none(), "the answer already ended");
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::StopSpeaking]
    );
    let id = ask(&mut state, "again");
    state.voice.take_commands();
    assert!(matches!(state.stop(), Some(Action::Cancel)));
    assert!(
        state
            .voice
            .take_commands()
            .contains(&VoiceCommand::StopSpeaking)
    );
    let _ = id;
}

#[test]
fn listening_pauses_while_answering_typing_or_in_a_dialog() {
    let mut state = listening();
    state.input = "typing".into();
    state.sync_voice_pauses();
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::Pause(PauseReason::Typing)]
    );
    state.sync_voice_pauses();
    assert!(state.voice.take_commands().is_empty(), "no repeats");
    state.input.clear();
    state.sync_voice_pauses();
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::Resume(PauseReason::Typing)]
    );
    let id = ask(&mut state, "go");
    state.sync_voice_pauses();
    let commands = state.voice.take_commands();
    assert!(commands.contains(&VoiceCommand::Pause(PauseReason::Answering)));
    state.on_reply(id, done());
    state.sync_voice_pauses();
    assert!(
        state
            .voice
            .take_commands()
            .contains(&VoiceCommand::Resume(PauseReason::Answering))
    );
    state.tools.approval = Some(crate::tools::ApprovalPrompt {
        call: PendingCall {
            id: "c".into(),
            name: "a__b".into(),
            arguments: "{}".into(),
        },
        respond: None,
    });
    state.sync_voice_pauses();
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::Pause(PauseReason::Dialog)]
    );
}

#[test]
fn a_spoken_approve_never_answers_a_dialog() {
    let mut state = listening();
    state.tools.approval = Some(crate::tools::ApprovalPrompt {
        call: PendingCall {
            id: "c".into(),
            name: "files__delete".into(),
            arguments: "{}".into(),
        },
        respond: None,
    });
    assert!(
        state
            .on_voice_event(VoiceEvent::Transcript("yes approve it".into()))
            .is_none()
    );
    assert!(state.tools.approval.is_some(), "still waiting for a click");
    assert!(state.input.is_empty(), "the words were dropped, not typed");
}

#[test]
fn dictated_text_does_not_pause_listening_but_typing_after_it_does() {
    let mut state = listening();
    state.voice.set_auto_send(false);
    state.on_voice_event(VoiceEvent::Transcript("first sentence".into()));
    state.sync_voice_pauses();
    assert!(
        state.voice.take_commands().is_empty(),
        "the box holds only dictated words, so the mic stays open"
    );
    state.on_voice_event(VoiceEvent::Transcript("second sentence".into()));
    assert_eq!(state.input, "first sentence second sentence");
    state.input.push_str(" and a typed end");
    state.sync_voice_pauses();
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::Pause(PauseReason::Typing)]
    );
}

#[cfg(feature = "audio")]
#[test]
fn audio_confirmations_also_drop_what_is_heard() {
    let mut state = listening();
    state.audio.confirm_modal = Some(crate::audio_state::ConfirmUnload {
        audio_model: "kokoro".into(),
        chat_model: "chat".into(),
        dont_ask_again: false,
    });
    assert!(
        state
            .on_voice_event(VoiceEvent::Transcript("load it".into()))
            .is_none()
    );
    assert!(state.input.is_empty());
    state.sync_voice_pauses();
    assert_eq!(
        state.voice.take_commands(),
        vec![VoiceCommand::Pause(PauseReason::Dialog)]
    );
}

#[test]
fn nothing_is_taken_while_the_app_is_speaking() {
    let mut state = listening();
    state.on_voice_event(VoiceEvent::State(VoiceState::Speaking));
    assert!(
        state
            .on_voice_event(VoiceEvent::Transcript("an echo of the answer".into()))
            .is_none()
    );
    assert!(state.input.is_empty());
}

#[test]
fn switching_chat_or_model_stops_the_speech() {
    let mut state = listening();
    state.new_chat();
    assert!(
        state
            .voice
            .take_commands()
            .contains(&VoiceCommand::StopSpeaking)
    );
    state.open_chat(slimllm_core::chats::Chat::new());
    assert!(
        state
            .voice
            .take_commands()
            .contains(&VoiceCommand::StopSpeaking)
    );
    state.choose_model("other");
    assert!(
        state
            .voice
            .take_commands()
            .contains(&VoiceCommand::StopSpeaking)
    );
}

#[test]
fn closing_the_window_stops_the_runtime_and_frees_the_engines() {
    let config = slimllm_core::voice_config::VoiceConfig {
        enabled: true,
        input_device: "file:fake.wav".into(),
        ..Default::default()
    };
    let options = VoiceOptions {
        config,
        data_dir: std::env::temp_dir(),
        install_dir: std::env::temp_dir(),
        factory: Arc::new(FakeFactory::new()),
        config_path: None,
        encoder: Arc::new(|_: &std::path::Path| Err("no encoder in this test".into())),
    };
    let mut backend = VoiceBackend::new(options, Arc::new(|| {}));
    let mut state = state();
    backend.setup_state(&mut state);
    assert!(state.voice.available);
    state.voice.set_on(true);
    backend.flush(&mut state);
    let start = std::time::Instant::now();
    while state
        .voice
        .ui
        .as_ref()
        .is_some_and(|u| u.state == VoiceState::Loading)
    {
        for action in backend.poll(&mut state) {
            let _ = action;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "never left Loading"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let began = std::time::Instant::now();
    backend.shutdown();
    assert!(began.elapsed() < std::time::Duration::from_secs(2));
}
