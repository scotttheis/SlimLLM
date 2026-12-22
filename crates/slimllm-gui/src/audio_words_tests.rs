use std::collections::HashSet;
use std::fs;

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::session::Session;
use slimllm_audio::words::{WordRule, list_names, load_list, save_list};

use super::{AudioWordsState, WordAction, apply_rules_to_session};

fn rule(find: &str, replace: &str, whole_word: bool, match_case: bool) -> WordRule {
    WordRule {
        find: find.into(),
        replace: replace.into(),
        whole_word,
        match_case,
    }
}

#[test]
fn ordered_rules_apply_to_each_previous_result() {
    let lines = vec!["I like gray.".to_owned()];
    let rules = [
        rule("gray", "grey", true, true),
        rule("grey", "silver", true, true),
    ];

    assert_eq!(
        slimllm_audio::words::apply_rules(&lines, &rules),
        vec![Some("I like silver.".to_owned())]
    );
}

#[test]
fn whole_word_and_match_case_flags_are_respected() {
    let lines = vec!["Cat catalog CAT".to_owned()];
    let rules = [rule("Cat", "fox", true, true)];
    let insensitive = [rule("cat", "fox", true, false)];

    assert_eq!(
        slimllm_audio::words::apply_rules(&lines, &rules),
        vec![Some("fox catalog CAT".to_owned())]
    );
    assert_eq!(
        slimllm_audio::words::apply_rules(&lines, &insensitive),
        vec![Some("fox catalog fox".to_owned())]
    );
}

#[test]
fn apply_edits_and_flags_only_changed_session_lines() {
    let mut session = Session::from_text(
        "Words",
        "Cat catalog. Unchanged sentence.",
        BookSettings::default(),
        None,
    )
    .expect("session is valid");
    let audio = session.audio_path("1").expect("line exists");
    fs::write(audio, b"wav").expect("temporary session accepts audio");
    session
        .record_line_done("1", None, "FakeEngine".into(), 1.0)
        .expect("completed line is valid");

    let changed = apply_rules_to_session(&mut session, &[rule("Cat", "Fox", true, true)])
        .expect("rules apply");

    assert_eq!(changed, vec!["1"]);
    assert_eq!(session.book().lines[0].text, "Fox catalog.");
    assert_eq!(session.book().lines[0].status, LineStatus::Stale);
    assert_eq!(session.book().lines[1].text, "Unchanged sentence.");
    assert_eq!(session.book().lines[1].status, LineStatus::None);
}

#[test]
fn named_lists_round_trip_rules_and_names() {
    let directory = tempfile::tempdir().expect("tempdir is available");
    let rules = vec![rule("colour", "color", true, false)];

    save_list(directory.path(), "UK to US", &rules).expect("list saves");

    assert_eq!(
        list_names(directory.path()).expect("names load"),
        vec!["UK to US".to_owned()]
    );
    assert_eq!(
        load_list(directory.path(), "UK to US").expect("list loads"),
        rules
    );
}

#[test]
fn apply_request_is_refused_with_the_busy_message() {
    let mut state = AudioWordsState::default();
    state.rules.push(rule("x", "y", false, false));

    assert!(state.request_apply(Some("Stop generation first")).is_none());
    assert_eq!(state.message.as_deref(), Some("Stop generation first"));
}

#[test]
fn audio_state_refuses_apply_while_generation_is_paused() {
    let mut audio = crate::audio_state::AudioState {
        generating: true,
        generation: crate::audio_gen::AudioGenState {
            phase: slimllm_audio::worker::GenState::Paused,
            ..Default::default()
        },
        ..Default::default()
    };

    assert!(
        audio
            .request_word_action(WordAction::Apply { rules: Vec::new() })
            .is_none()
    );
    assert_eq!(
        audio.words.message.as_deref(),
        Some("Stop generation first")
    );
}

#[test]
fn replies_mark_only_reported_lines_as_changed() {
    let mut state = AudioWordsState::default();
    state.on_apply_finished(Ok(vec!["1".into(), "3".into()]));

    assert_eq!(
        state.changed_line_ids,
        HashSet::from(["1".to_owned(), "3".to_owned()])
    );
    assert_eq!(state.message.as_deref(), Some("2 lines changed."));
}
