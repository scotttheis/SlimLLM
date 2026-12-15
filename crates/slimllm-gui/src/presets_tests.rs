//! Presets and system prompts: what reaches the server, editing, saving, bad files.

use slimllm_core::presets::PresetFile;

use super::*;
use crate::backend::tests::{ask, setup, until};
use crate::state::Role;
use crate::view::tests::state;

fn open_window(state: &mut GuiState, tab: Tab) {
    state.preset_window = Some(PresetWindow {
        tab,
        ..Default::default()
    });
}

fn fill(state: &mut GuiState, values: &[&str]) {
    let form = state.preset_window.as_mut().unwrap().form.as_mut().unwrap();
    for (field, value) in form.fields.iter_mut().zip(values) {
        field.1 = (*value).to_owned();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chosen_preset_and_prompt_reach_the_server() {
    let (mut state, mut backend, _) = setup(Some("mock-model")).await;
    let precise = state
        .presets
        .presets
        .iter()
        .position(|p| p.name == "precise");
    state.use_preset(precise);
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
    assert!(answer.contains("\"temperature\":0.2"), "{answer}");
    assert!(answer.contains("\"top_p\":0.9"), "{answer}");

    // "(none)" for both: no sampler fields, no system message.
    state.use_preset(None);
    state.use_prompt(None);
    assert_eq!(state.prompt_label(), "(none)");
    assert!(state.preset_params().is_empty());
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

    open_window(&mut state, Tab::Presets);
    state.edit_item(None);
    fill(&mut state, &["", "0.5"]);
    assert!(state.save_form().is_none());
    assert!(
        state
            .preset_window
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("empty")
    );
    fill(&mut state, &["precise"]);
    assert!(state.save_form().is_none(), "name already used");
    fill(&mut state, &["mine", "warm"]);
    assert!(state.save_form().is_none());
    let error = state.preset_window.as_ref().unwrap().error.clone().unwrap();
    assert!(error.contains("temperature"), "{error}");
    fill(
        &mut state,
        &["mine", "0.5", "", "40", "", "", "64", "", "END, STOP"],
    );
    assert!(matches!(state.save_form(), Some(Action::SavePresets)));
    let mine = state.presets.preset("mine").unwrap();
    assert_eq!(
        (mine.temperature, mine.top_k, mine.max_tokens),
        (Some(0.5), Some(40), Some(64))
    );
    assert_eq!(mine.stop, ["END", "STOP"]);

    // Renaming the chat's preset keeps the chat on it.
    let index = state.presets.presets.iter().position(|p| p.name == "mine");
    state.use_preset(index);
    state.edit_item(index);
    fill(&mut state, &["ours"]);
    assert!(state.save_form().is_some());
    assert_eq!(state.chat.preset.as_deref(), Some("ours"));

    // A new system prompt; the chat stores its text.
    open_window(&mut state, Tab::Prompts);
    state.edit_item(None);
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
        r#"{"format_version":1,"presets":[{"name":"x","temp":1}]}"#,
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
async fn a_failed_presets_write_is_shown_in_the_window() {
    let (mut state, mut backend, _) = setup(None).await;
    let tmp = tempfile::tempdir().unwrap();
    // A folder where the file should be: the write fails.
    backend.presets_path = Some(tmp.path().to_path_buf());
    open_window(&mut state, Tab::Presets);
    backend.perform(&mut state, Action::SavePresets);
    let error = state.preset_window.as_ref().unwrap().error.clone().unwrap();
    assert!(error.starts_with("Could not save presets"), "{error}");
}
