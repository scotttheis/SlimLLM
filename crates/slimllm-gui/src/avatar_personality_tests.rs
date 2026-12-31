use eframe::egui;
use slimllm_core::personalities::Personalities;

use super::*;
use crate::view::tests::{frame, pointer, sized, state};
use crate::voice_state::VoiceUi;
use slimllm_voice::runtime::VoiceState;

fn click(ctx: &egui::Context, state: &mut GuiState, id: egui::Id) {
    for _ in 0..8 {
        frame(ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("{id:?} is not drawn"))
        .rect
        .center();
    for down in [None, Some(true), Some(false), None] {
        frame(ctx, state, pointer(at, down));
    }
}

#[test]
fn new_opens_the_pane_and_its_words_reach_the_model_in_that_tab_only() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut state = state();
    state.avatar.open(dir.path());
    state.chat.system_prompt = Some("From Chat.".into());
    state.select_tool(Tool::Assistant);
    assert_eq!(state.system_words().as_deref(), Some("From Chat."));

    click(&ctx, &mut state, new_id());
    assert!(state.avatar.personas.open);
    // Without words it still acts as before.
    assert_eq!(state.system_words().as_deref(), Some("From Chat."));
    click(&ctx, &mut state, words_id());
    let typed = egui::RawInput {
        events: vec![egui::Event::Text("Talk like a pirate.".into())],
        ..sized(1200.0, 800.0)
    };
    frame(&ctx, &mut state, typed);
    let told = state.history().remove(0).content;
    assert!(told.ends_with("Talk like a pirate."), "{told}");
    let saved = Personalities::load(dir.path()).unwrap();
    assert_eq!(saved.of(None).unwrap().words, "Talk like a pirate.");

    state.select_tool(Tool::Chat);
    assert_eq!(state.system_words().as_deref(), Some("From Chat."));
}

#[test]
fn an_avatar_without_a_personality_gets_one_by_typing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut state = state();
    state.avatar.open(dir.path());
    let kora = state.avatar.personas.book.add();
    state.avatar.personas.book.rename(&kora, "Kiana").unwrap();
    state.avatar.choose(Some("Kiana".into()));
    state.select_tool(Tool::Assistant);
    click(&ctx, &mut state, edit_id());
    click(&ctx, &mut state, words_id());
    // Looking at it makes nothing.
    assert!(state.avatar.personas.book.by_avatar.is_empty());
    for text in ["Be", " kind."] {
        let typed = egui::RawInput {
            events: vec![egui::Event::Text(text.into())],
            ..sized(1200.0, 800.0)
        };
        frame(&ctx, &mut state, typed);
    }
    let saved = Personalities::load(dir.path()).unwrap();
    let own = saved.of(Some("Kiana")).unwrap();
    // The name was taken by another one, which stays as it was.
    assert_eq!(
        (own.name.as_str(), own.words.as_str()),
        ("Kiana 2", "Be kind.")
    );
    assert_eq!((saved.list.len(), saved.list[0].words.as_str()), (2, ""));
}

#[test]
fn each_personality_has_its_own_switched_off_gestures() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    state.avatar.open(dir.path());
    state.avatar_view.gestures.off.insert("nod".into());
    let name = state.avatar.personas.book.add();
    state.use_personality();
    assert_eq!(state.avatar_view.gestures.own, None);
    state.avatar.personas.book.choose(None, &name);
    state.use_personality();
    let own = state.avatar_view.gestures.own.as_mut().unwrap();
    // A new one starts with the avatar's own.
    assert!(own.contains("nod"));
    own.insert("bow".into());
    state.keep_gestures();
    let saved = Personalities::load(dir.path()).unwrap();
    let kept = saved.of(None).unwrap().gestures_off.clone().unwrap();
    assert!(kept.contains("bow"));
    assert!(state.avatar_view.gestures.off.contains("nod"));
    // Ticked back to the avatar's own, it follows the avatar again.
    let own = state.avatar_view.gestures.own.as_mut().unwrap();
    own.clone_from(&["nod".to_owned()].into());
    state.keep_gestures();
    let saved = Personalities::load(dir.path()).unwrap();
    assert_eq!(saved.of(None).unwrap().gestures_off, None);
}

#[test]
fn the_avatars_voice_is_spoken_in_the_assistant_tab_only() {
    let mut state = state();
    state.voice.voices = vec!["alba".into(), "marius".into()];
    state.voice.prefs.voice = "alba".into();
    state
        .avatar
        .personas
        .book
        .set_voice(None, Some("marius".into()));
    state.select_tool(Tool::Assistant);
    state.sync_avatar_voice();
    assert_eq!(state.voice.speaking_voice(), "marius");
    // An answer that is being read is finished in the same voice.
    state.select_tool(Tool::Chat);
    let voice = |state| VoiceUi {
        state,
        level: 0.0,
        error: None,
        settings_open: false,
    };
    state.voice.ui = Some(voice(VoiceState::Speaking));
    state.sync_avatar_voice();
    assert_eq!(state.voice.speaking_voice(), "marius");
    state.voice.ui = Some(voice(VoiceState::Listening));
    state.sync_avatar_voice();
    assert_eq!(state.voice.speaking_voice(), "alba");
}
