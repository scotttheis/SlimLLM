use eframe::egui;

use super::*;
use crate::audio_words::{AudioWordsState, WordAction};
use slimllm_audio::words::WordRule;

#[test]
fn word_replacer_window_renders_named_lists_rules_and_apply() {
    let ctx = egui::Context::default();
    let mut state = AudioWordsState {
        open: true,
        rules: vec![WordRule {
            find: "color".into(),
            replace: "colour".into(),
            whole_word: true,
            match_case: false,
        }],
        list_names: vec!["US to UK".into()],
        list_name: "US to UK".into(),
        ..Default::default()
    };
    let mut actions = Vec::<WordAction>::new();

    ctx.run_ui(egui::RawInput::default(), |ui| {
        window(ui.ctx(), &mut state, false, false, false, &mut actions);
    })
    .drop_without_applying_deltas();

    for id in [window_id(), rule_find_id(0), rule_replace_id(0), apply_id()] {
        assert!(
            ctx.read_response(id).is_some(),
            "control {id:?} was not rendered"
        );
    }
    assert!(actions.is_empty());
}

#[test]
fn busy_apply_is_disabled_and_reports_the_guard_message() {
    let ctx = egui::Context::default();
    let mut state = AudioWordsState {
        open: true,
        rules: vec![WordRule {
            find: "a".into(),
            replace: "b".into(),
            whole_word: false,
            match_case: false,
        }],
        ..Default::default()
    };
    let mut actions = Vec::new();

    ctx.run_ui(egui::RawInput::default(), |ui| {
        window(ui.ctx(), &mut state, true, true, true, &mut actions);
    })
    .drop_without_applying_deltas();

    assert!(ctx.read_response(apply_id()).is_some());
    assert!(actions.is_empty());
    assert_eq!(state.message.as_deref(), Some("Stop generation first"));
}
