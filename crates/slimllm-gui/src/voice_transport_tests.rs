use eframe::egui;
use slimllm_voice::runtime::{VoiceEvent, VoiceState};

use super::{Key, key_id};
use crate::state::{GuiState, Role, Tool};
use crate::view::tests::{frame, pointer, sized, state};
use crate::view_feed::{bubble_id, resume_button_id};
use crate::voice_state::VoiceCommand;

fn answered() -> GuiState {
    let mut state = state();
    for (role, text) in [
        (Role::User, "First?"),
        (Role::Assistant, "An older answer."),
        (Role::User, "Second?"),
        (Role::Assistant, "The newest answer."),
    ] {
        state.push(role, text);
    }
    state.voice.available = true;
    state.voice.set_on(true);
    state.on_voice_event(VoiceEvent::State(VoiceState::Ready));
    state.voice.take_commands();
    state
}

fn draw(ctx: &egui::Context, state: &mut GuiState) {
    for _ in 0..3 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
}

fn press(ctx: &egui::Context, state: &mut GuiState, key: Key) {
    draw(ctx, state);
    let at = ctx.read_response(key_id(key)).expect("drawn").rect.center();
    for down in [None, Some(true), Some(false), None] {
        frame(ctx, state, pointer(at, down));
    }
}

fn shown(state: &mut GuiState) -> bool {
    let ctx = egui::Context::default();
    draw(&ctx, state);
    ctx.read_response(key_id(Key::Play)).is_some()
}

#[test]
fn the_keys_and_continue_sit_under_the_answer_being_read() {
    for tool in [Tool::Chat, Tool::Assistant] {
        let mut state = answered();
        state.select_tool(tool);
        let ctx = egui::Context::default();
        draw(&ctx, &mut state);
        let rect = |id| ctx.read_response(id).unwrap().rect;
        let newest = state.transport().unwrap().line;
        assert_eq!(state.lines[newest].text, "The newest answer.");
        let (play, stop) = (rect(key_id(Key::Play)), rect(key_id(Key::Stop)));
        assert!(play.top() >= rect(bubble_id(newest)).bottom(), "{tool:?}");
        assert!(play.right() < stop.left());
        let row = rect(bubble_id(newest));
        assert!(stop.right() >= row.right() - 1.0, "{tool:?}: at the right");
        let resume = rect(resume_button_id());
        assert!(resume.top() >= row.bottom() - 1.0, "{tool:?}");
        assert!(!resume.intersects(play), "{tool:?}: {resume} {play}");
    }
}

#[test]
fn under_a_wide_answer_the_keys_end_where_the_bubble_ends() {
    for tool in [Tool::Chat, Tool::Assistant] {
        let mut state = answered();
        state.push(Role::Assistant, "A long answer goes on. ".repeat(40));
        state.select_tool(tool);
        let ctx = egui::Context::default();
        draw(&ctx, &mut state);
        let line = state.transport().unwrap().line;
        let bubble = ctx.read_response(bubble_id(line)).unwrap().rect;
        let stop = ctx.read_response(key_id(Key::Stop)).unwrap().rect;
        assert!(
            (stop.right() - bubble.right()).abs() < 1.5,
            "{tool:?}: {stop} {bubble}"
        );
        assert!(stop.top() >= bubble.bottom());
    }
}

#[test]
fn play_pause_and_stop_do_their_work() {
    let ctx = egui::Context::default();
    let mut state = answered();
    press(&ctx, &mut state, Key::Pause);
    assert_eq!(state.voice.take_commands(), [], "nothing is being read");
    press(&ctx, &mut state, Key::Play);
    let commands = state.voice.take_commands();
    assert!(
        matches!(&commands[..], [VoiceCommand::Delta { text, .. }, VoiceCommand::EndAnswer(_)]
            if text == "The newest answer."),
        "{commands:?}"
    );
    state.on_voice_event(VoiceEvent::State(VoiceState::Speaking));
    press(&ctx, &mut state, Key::Pause);
    press(&ctx, &mut state, Key::Play);
    press(&ctx, &mut state, Key::Stop);
    assert_eq!(
        state.voice.take_commands(),
        [
            VoiceCommand::SetSpeechPaused(true),
            VoiceCommand::SetSpeechPaused(false),
            VoiceCommand::StopSpeaking,
        ]
    );
}

#[test]
fn they_stay_while_an_answer_arrives_and_go_with_voice() {
    let mut state = answered();
    state.streaming = Some(7);
    assert!(shown(&mut state), "it is read while it arrives");
    state.streaming = None;
    state.voice.set_speak(false);
    assert!(!shown(&mut state));
    state.voice.set_speak(true);
    assert!(shown(&mut state));
    state.voice.set_on(false);
    assert!(!shown(&mut state));
}
