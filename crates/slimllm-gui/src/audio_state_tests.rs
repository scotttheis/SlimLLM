use std::path::PathBuf;

use slimllm_audio::traits::{Device, ModelEntry as AudioModelEntry};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::ModelEntry as ChatModelEntry;
use slimllm_core::engine::lease::Lease;

use super::{AudioAction, AudioRibbonTab, AudioState};
use crate::ribbon::RibbonTab;
use crate::state::{Action, GuiState, Role, Tool};

fn state() -> GuiState {
    let mut state = GuiState::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("chat-model".into()),
    });
    state.audio.enabled = true;
    state.audio.models.push(audio_model("kokoro"));
    state.audio.select_model("kokoro");
    state
}

fn audio_model(id: &str) -> AudioModelEntry {
    AudioModelEntry {
        id: id.into(),
        engine: "kokoro".into(),
        dir: PathBuf::new(),
        approx_vram_mb: 2_000,
    }
}

fn chat_model(id: &str, status: &str) -> ChatModelEntry {
    ChatModelEntry {
        id: id.into(),
        status: Some(status.into()),
        size_bytes: None,
    }
}

#[test]
fn switching_tools_keeps_chat_audio_and_streaming_state() {
    let mut state = state();
    state.push(Role::User, "already here");
    state.input = "still typed".into();
    state.streaming = Some(14);
    state.audio.select_model("kokoro");

    state.select_tool(Tool::Audio);
    state.select_tool(Tool::Chat);

    assert_eq!(
        state.lines.last().map(|line| line.text.as_str()),
        Some("already here")
    );
    assert_eq!(state.input, "still typed");
    assert_eq!(state.audio.selected_model.as_deref(), Some("kokoro"));
    assert_eq!(
        state.streaming,
        Some(14),
        "switching never cancels an answer"
    );
}

#[test]
fn gpu_load_with_a_loaded_chat_model_opens_the_named_confirm_modal() {
    let mut state = state();
    state.model_list.models = vec![chat_model("Qwen3.8-27B-Q4_K_M", "loaded")];

    assert!(state.audio.request_load(&state.model_list).is_none());

    let modal = state.audio.confirm_modal.as_ref().expect("confirm modal");
    assert_eq!(modal.audio_model, "kokoro");
    assert_eq!(modal.chat_model, "Qwen3.8-27B-Q4_K_M");
    assert!(!state.audio.busy);
}

#[test]
fn cancelling_the_confirm_modal_does_not_start_a_load_or_change_confirmation() {
    let mut state = state();
    state.model_list.models = vec![chat_model("chat-model", "loaded")];
    state.audio.request_load(&state.model_list);

    state.audio.cancel_confirm();

    assert!(state.audio.confirm_modal.is_none());
    assert!(state.audio.confirm_unload);
    assert!(!state.audio.busy);
}

#[test]
fn confirming_load_can_disable_future_prompts() {
    let mut state = state();
    state.model_list.models = vec![chat_model("chat-model", "loaded")];
    state.audio.request_load(&state.model_list);
    if let Some(modal) = state.audio.confirm_modal.as_mut() {
        modal.dont_ask_again = true;
    }

    let action = state.audio.confirm_load();
    assert!(matches!(
        action,
        Some(Action::Audio(AudioAction::Load {
            device: Device::Gpu,
            ..
        }))
    ));
    assert!(!state.audio.confirm_unload);
    state.audio.busy = false;
    assert!(matches!(
        state.audio.request_load(&state.model_list),
        Some(Action::Audio(AudioAction::Load { .. }))
    ));
}

#[test]
fn load_without_a_loaded_chat_model_goes_straight_to_the_selected_device() {
    let mut gpu_state = state();
    gpu_state.model_list.models = vec![chat_model("chat-model", "unloaded")];
    assert!(matches!(
        gpu_state.audio.request_load(&gpu_state.model_list),
        Some(Action::Audio(AudioAction::Load {
            device: Device::Gpu,
            ..
        }))
    ));

    let mut cpu = state();
    cpu.audio.device = Device::Cpu;
    cpu.model_list.models = vec![chat_model("chat-model", "loaded")];
    assert!(matches!(
        cpu.audio.request_load(&cpu.model_list),
        Some(Action::Audio(AudioAction::Load {
            device: Device::Cpu,
            ..
        }))
    ));
}

#[test]
fn a_gpu_lease_blocks_chat_send_and_names_audio_in_the_banner() {
    let mut state = state();
    state.audio.lease = Some(Lease::for_this_process("kokoro"));
    state.input = "hello".into();

    assert!(state.submit().is_none());
    assert_eq!(
        state.audio.chat_lease_reason().as_deref(),
        Some("The GPU is in use by Audio (kokoro).")
    );
    assert!(state.lines.iter().all(|line| line.role != Role::User));
}

#[test]
fn unload_while_generating_is_refused_with_a_plain_message() {
    let mut audio = AudioState {
        loaded_model: Some("kokoro".into()),
        generating: true,
        ..AudioState::default()
    };

    assert!(audio.request_unload().is_none());
    assert_eq!(audio.error.as_deref(), Some("Stop generation first"));
    assert_eq!(audio.unload_blocked(), Some("Stop generation first"));
}

#[test]
fn audio_tabs_are_exact_and_chat_tabs_keep_their_existing_list() {
    let mut state = state();
    let audio: Vec<_> = AudioState::tabs()
        .into_iter()
        .map(AudioRibbonTab::label)
        .collect();
    assert_eq!(audio, ["Tools", "View", "Help"]);
    assert_eq!(
        state.ribbon_tabs(),
        [RibbonTab::Tools, RibbonTab::View, RibbonTab::Help]
    );
    state.tools.configured = true;
    assert_eq!(
        state.ribbon_tabs(),
        [RibbonTab::Tools, RibbonTab::View, RibbonTab::Help]
    );
}

/// Audio outlines the next step like Chat: Load for the chosen model, Unload while a model
/// is loaded, nothing for a model that was just unloaded.
#[test]
fn audio_outlines_load_or_unload_as_the_next_step() {
    use crate::audio_state::AudioReply;
    use crate::models::NextStep;
    let mut state = state();
    state.audio.models.push(audio_model("piper"));
    assert_eq!(state.audio.next_step(), Some(NextStep::Load));
    state.audio.loaded_model = Some("kokoro".into());
    assert_eq!(
        state.audio.next_step(),
        Some(NextStep::Unload),
        "a model is loaded"
    );
    state.audio.select_model("piper");
    assert_eq!(state.audio.next_step(), Some(NextStep::Unload));
    state.audio.loaded_model = Some("piper".into());
    state.audio.select_model("piper");
    state.on_audio_reply(AudioReply::Unloaded {
        result: Err("test".into()),
        lease: None,
    });
    assert_eq!(state.audio.loaded_model, None);
    assert_eq!(state.audio.next_step(), None, "it was just unloaded");
    state.audio.select_model("kokoro");
    assert_eq!(state.audio.next_step(), Some(NextStep::Load));
}
