//! Names of the tools `slimllm mcp` can offer, used to filter and validate `[mcp_server]`.

/// Every tool `slimllm mcp` can offer.
pub const ALL_TOOLS: &[&str] = &[
    "list_models",
    "favorite_model",
    "reset_pane_widths",
    "view_settings",
    "app_info",
    "open_link",
    "window_voice",
    "window_popups",
    "answer_popup",
    "stop_window",
    "set_install_folder",
    "chat_tools",
    "set_chat_tools",
    "keep_loaded",
    "update_status",
    "update_install",
    "engine_status",
    "chat",
    "load_model",
    "unload_model",
    "start_engine",
    "stop_engine",
    "open_cli",
    "list_saved_chats",
    "get_saved_chat",
    "create_saved_chat",
    "save_saved_chat",
    "rename_saved_chat",
    "delete_saved_chat",
    "send_saved_chat",
    "redo_saved_chat",
    "continue_saved_chat",
    "edit_saved_chat_message",
    "remove_saved_chat_turn",
    "compact_saved_chat",
    "list_system_prompts",
    "save_system_prompt",
    "delete_system_prompt",
    "list_profiles",
    "set_load_mode",
    "set_models_folder",
    "refresh_models",
    "list_api_keys",
    "create_api_key",
    "revoke_api_key",
    "doctor",
    "recent_errors",
    "benchmark",
    "internet_search",
    "internet_fetch",
    "list_configured_mcp",
    "call_configured_mcp_tool",
    "read_configured_resource",
    "get_configured_prompt",
    "embed_text",
    "index_folder",
    "search_index",
    "list_indexes",
    "delete_index",
    "spell_check",
    "add_spelling_word",
    "setup_status",
    "setup_install",
    "setup_cancel",
    "models_list",
    "models_scan",
    "models_get",
    "models_get_status",
    "models_cancel",
    "hf_status",
    "hf_connect",
    "hf_disconnect",
    #[cfg(feature = "voice")]
    "voice_list",
    #[cfg(feature = "voice")]
    "voice_devices",
    #[cfg(feature = "voice")]
    "voice_say",
    #[cfg(feature = "voice")]
    "voice_transcribe",
    #[cfg(feature = "voice")]
    "voice_record",
    #[cfg(feature = "voice")]
    "voice_prepare",
    #[cfg(feature = "audio")]
    "audio_model_catalog",
    #[cfg(feature = "audio")]
    "audio_download_model",
    #[cfg(feature = "audio")]
    "audio_download_status",
    #[cfg(feature = "audio")]
    "audio_cancel_download",
    #[cfg(feature = "audio")]
    "audio_add_own_model",
    #[cfg(feature = "audio")]
    "audio_remove_own_model",
    #[cfg(feature = "audio")]
    "audio_rename_model",
    #[cfg(feature = "audio")]
    "audio_forget_token",
    #[cfg(feature = "audio")]
    "audio_list_models",
    #[cfg(feature = "audio")]
    "audio_list_books",
    #[cfg(feature = "audio")]
    "audio_list_narrators",
    #[cfg(feature = "audio")]
    "audio_create_book",
    #[cfg(feature = "audio")]
    "audio_import_file",
    #[cfg(feature = "audio")]
    "audio_open_book",
    #[cfg(feature = "audio")]
    "audio_save_book",
    #[cfg(feature = "audio")]
    "audio_get_book",
    #[cfg(feature = "audio")]
    "audio_edit_line_text",
    #[cfg(feature = "audio")]
    "audio_rename_book",
    #[cfg(feature = "audio")]
    "audio_clear_generated",
    #[cfg(feature = "audio")]
    "audio_list_word_lists",
    #[cfg(feature = "audio")]
    "audio_load_word_list",
    #[cfg(feature = "audio")]
    "audio_save_word_list",
    #[cfg(feature = "audio")]
    "audio_apply_word_rules",
    #[cfg(feature = "audio")]
    "audio_add_clip_narrator",
    #[cfg(feature = "audio")]
    "audio_add_prompt_narrator",
    #[cfg(feature = "audio")]
    "audio_update_narrator",
    #[cfg(feature = "audio")]
    "audio_delete_narrator",
    #[cfg(feature = "audio")]
    "audio_paste_text",
    #[cfg(feature = "audio")]
    "audio_clear_book",
    #[cfg(feature = "audio")]
    "audio_regenerate_all",
    #[cfg(feature = "audio")]
    "audio_convert_models",
    #[cfg(feature = "audio")]
    "audio_say",
    #[cfg(feature = "audio")]
    "audio_play",
    #[cfg(feature = "audio")]
    "audio_live_stream",
    #[cfg(feature = "audio")]
    "audio_playback_pause",
    #[cfg(feature = "audio")]
    "audio_playback_resume",
    #[cfg(feature = "audio")]
    "audio_playback_stop",
    #[cfg(feature = "audio")]
    "audio_set_narrator",
    #[cfg(feature = "audio")]
    "audio_add_preset_narrator",
    #[cfg(feature = "audio")]
    "audio_set_pauses",
    #[cfg(feature = "audio")]
    "audio_generate",
    #[cfg(feature = "audio")]
    "audio_pause",
    #[cfg(feature = "audio")]
    "audio_continue",
    #[cfg(feature = "audio")]
    "audio_regenerate_line",
    #[cfg(feature = "audio")]
    "audio_stop",
    #[cfg(feature = "audio")]
    "audio_export",
    #[cfg(feature = "audio")]
    "audio_cancel_export",
    #[cfg(feature = "audio")]
    "audio_status",
    #[cfg(feature = "audio")]
    "audio_release_lease",
    "image_models",
    "image_select_model",
    "image_create",
    "image_edit",
    "image_retry",
    "image_improve",
    "image_upscale",
    "image_load",
    "image_status",
    "image_stop",
    "image_release",
    "image_list",
    "image_get",
    "image_export",
    "image_manage",
    "image_folder",
    "image_output",
    "image_prompt",
];
/// Voice tools (task 10.5); offered only with the `voice` feature and `[voice] enabled`.
pub const VOICE_TOOLS: &[&str] = &[
    "voice_list",
    "voice_devices",
    "voice_say",
    "voice_transcribe",
    "voice_record",
    "voice_prepare",
];

#[cfg(feature = "audio")]
pub const AUDIO_TOOLS: &[&str] = &[
    "audio_model_catalog",
    "audio_download_model",
    "audio_download_status",
    "audio_cancel_download",
    "audio_add_own_model",
    "audio_remove_own_model",
    "audio_rename_model",
    "audio_rename_model",
    "audio_forget_token",
    "audio_list_models",
    "audio_list_books",
    "audio_list_narrators",
    "audio_create_book",
    "audio_import_file",
    "audio_open_book",
    "audio_save_book",
    "audio_get_book",
    "audio_edit_line_text",
    "audio_rename_book",
    "audio_clear_generated",
    "audio_list_word_lists",
    "audio_load_word_list",
    "audio_save_word_list",
    "audio_apply_word_rules",
    "audio_add_clip_narrator",
    "audio_add_prompt_narrator",
    "audio_update_narrator",
    "audio_delete_narrator",
    "audio_paste_text",
    "audio_clear_book",
    "audio_regenerate_all",
    "audio_convert_models",
    "audio_say",
    "audio_play",
    "audio_live_stream",
    "audio_playback_pause",
    "audio_playback_resume",
    "audio_playback_stop",
    "audio_set_narrator",
    "audio_add_preset_narrator",
    "audio_set_pauses",
    "audio_generate",
    "audio_pause",
    "audio_continue",
    "audio_regenerate_line",
    "audio_stop",
    "audio_export",
    "audio_cancel_export",
    "audio_status",
    "audio_release_lease",
];
/// Offered only with `[mcp_server] allow_engine_control = true`.
pub const ENGINE_CONTROL_TOOLS: [&str; 10] = [
    "load_model",
    "unload_model",
    "start_engine",
    "stop_engine",
    "set_load_mode",
    "set_models_folder",
    "refresh_models",
    "open_cli",
    // Not an engine tool either: it can give the chat full access.
    "set_chat_tools",
    // Not an engine tool, but it replaces the program: the same switch guards it.
    "update_install",
];

/// Refuses grants that name a SlimLLM tool that does not exist, so a typo cannot silently
/// leave a game key without the tool the user meant to give it. Names containing `__` are
/// configured outbound tools (`<server>__<tool>`) for game chat and are checked at use.
pub(crate) fn check_grant_names(
    settings: &slimllm_core::mcp_config::McpServerConfig,
) -> slimllm_core::Result<()> {
    for (key_name, tools) in &settings.grants {
        if let Some(bad) = tools
            .iter()
            .find(|tool| !tool.contains("__") && !ALL_TOOLS.contains(&tool.as_str()))
        {
            return Err(slimllm_core::Error::Message(format!(
                "[mcp_server.grants].{key_name}: unknown tool '{bad}'. Use a SlimLLM tool name \
                 (see docs/MCP.md) or a configured tool as '<server>__<tool>'."
            )));
        }
    }
    Ok(())
}
