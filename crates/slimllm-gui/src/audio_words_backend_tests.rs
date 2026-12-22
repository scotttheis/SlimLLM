use std::sync::{Arc, Mutex};

use slimllm_audio::book::BookSettings;
use slimllm_audio::session::Session;
use slimllm_audio::words::WordRule;

use super::apply_action;
use crate::audio_words::{WordAction, WordReply};

#[test]
fn backend_saves_and_loads_a_named_rule_list() {
    let directory = tempfile::tempdir().unwrap();
    let rules = vec![WordRule {
        find: "colour".into(),
        replace: "color".into(),
        whole_word: true,
        match_case: false,
    }];

    assert!(matches!(
        apply_action(
            directory.path(),
            None,
            WordAction::SaveList {
                name: "US spelling".into(),
                rules: rules.clone(),
            }
        ),
        WordReply::ListSaved { result: Ok(_), .. }
    ));
    assert!(matches!(
        apply_action(
            directory.path(),
            None,
            WordAction::LoadList("US spelling".into())
        ),
        WordReply::ListLoaded {
            name,
            result: Ok(loaded),
        } if name == "US spelling" && loaded == rules
    ));
}

#[test]
fn backend_apply_edits_only_text_that_matches_rules() {
    let directory = tempfile::tempdir().unwrap();
    let session = Session::from_text(
        "Words",
        "Colour here. No change.",
        BookSettings::default(),
        None,
    )
    .unwrap();
    let session = Arc::new(Mutex::new(session));
    let rules = vec![WordRule {
        find: "Colour".into(),
        replace: "Color".into(),
        whole_word: true,
        match_case: true,
    }];
    let reply = apply_action(
        directory.path(),
        Some(Arc::clone(&session)),
        WordAction::Apply { rules },
    );

    assert!(matches!(reply, WordReply::Applied(Ok(ids)) if ids == ["1"]));
    let session = session.lock().unwrap();
    assert_eq!(session.book().lines[0].text, "Color here.");
    assert_eq!(session.book().lines[1].text, "No change.");
}
