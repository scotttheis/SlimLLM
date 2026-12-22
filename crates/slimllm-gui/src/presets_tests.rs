//! Personalities: what reaches the server, editing, saving, bad files.

use slimllm_core::presets::PresetFile;

use super::*;
use crate::backend::tests::{ask, setup, until};
use crate::state::Role;
use crate::view::tests::state;

fn open_window(state: &mut GuiState) {
    state.preset_window = Some(PresetWindow::default());
}

fn fill(state: &mut GuiState, values: &[&str]) {
    let form = state.preset_window.as_mut().unwrap().form.as_mut().unwrap();
    for (field, value) in form.fields.iter_mut().zip(values) {
        field.1 = (*value).to_owned();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chosen_personality_reaches_the_server() {
    let (mut state, mut backend, _) = setup(Some("mock-model")).await;
    state.use_prompt(Some(0));
    assert_eq!(state.prompt_label(), "assistant");
    let history = {
        state.push(Role::User, "x");
        let h = state.history();
        state.lines.pop();
        h
    };
    assert_eq!(history[0].role, "system");
    assert!(
        history[0]
            .content
            .starts_with("You are a helpful assistant")
    );
    // `PARAMS` answers with the request's fields other than messages, stream and model.
    ask(&mut state, &mut backend, "PARAMS");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    let answer = &state.lines.last().unwrap().text;
    assert!(!answer.contains("temperature"), "{answer}");

    // "(none)": no system message.
    state.use_prompt(None);
    assert_eq!(state.prompt_label(), "(none)");
    assert!(state.history().iter().all(|m| m.role != "system"));
}

#[test]
fn edits_are_checked_saved_and_reloaded() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("chat_presets.json");
    let mut state = state();
    state.load_presets(&path);
    assert_eq!(
        state.presets,
        PresetFile::default(),
        "missing file = built-ins"
    );

    open_window(&mut state);
    state.edit_item(None);
    fill(&mut state, &["", "", "Arr."]);
    assert!(state.save_form().is_none());
    let error = state.preset_window.as_ref().unwrap().error.clone().unwrap();
    assert!(error.contains("empty"), "{error}");
    fill(&mut state, &["assistant"]);
    assert!(state.save_form().is_none(), "name already used");

    // A new personality; the chat stores its text.
    fill(
        &mut state,
        &["pirate", "Talks like a pirate", "Arr. Answer as a pirate."],
    );
    assert!(state.save_form().is_some());
    let last = state.presets.system_prompts.len() - 1;
    state.use_prompt(Some(last));
    assert_eq!(
        state.chat.system_prompt.as_deref(),
        Some("Arr. Answer as a pirate.")
    );
    assert!(state.delete_item(last).is_some());
    assert_eq!(
        state.prompt_label(),
        "(custom)",
        "deleted prompt: text stays"
    );

    // The backend writes the file; a fresh state reads the same presets back.
    state.presets.save(&path).unwrap();
    let mut again = crate::view::tests::state();
    again.load_presets(&path);
    assert_eq!(again.presets, state.presets);
}

#[test]
fn a_bad_file_shows_an_error_and_uses_the_built_ins() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("chat_presets.json");
    std::fs::write(
        &path,
        r#"{"format_version":1,"system_prompts":[{"name":"x","prompt":"y","temp":1}]}"#,
    )
    .unwrap();
    let mut state = state();
    state.load_presets(&path);
    assert_eq!(state.presets, PresetFile::default());
    let note = &state.lines.last().unwrap().text;
    assert!(
        note.contains("unknown field") && note.contains("built-in"),
        "{note}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_write_is_shown_in_the_window() {
    let (mut state, mut backend, _) = setup(None).await;
    let tmp = tempfile::tempdir().unwrap();
    // A folder where the file should be: the write fails.
    backend.presets_path = Some(tmp.path().to_path_buf());
    open_window(&mut state);
    backend.perform(&mut state, Action::SavePresets);
    let error = state.preset_window.as_ref().unwrap().error.clone().unwrap();
    assert!(error.starts_with("Could not save personalities"), "{error}");
}
