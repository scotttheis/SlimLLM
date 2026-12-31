use super::*;

#[test]
fn missing_or_broken_file_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Prefs::load(dir.path()), Prefs::default());
    std::fs::write(dir.path().join(FILE), "not json").unwrap();
    assert_eq!(Prefs::load(dir.path()), Prefs::default());
}

#[test]
fn older_settings_restore_the_right_panel_and_save_the_fix() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), r#"{"show_side":false}"#).unwrap();

    let prefs = Prefs::load(dir.path());
    assert!(prefs.show_side);
    assert!(prefs.side_fix_101);

    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(FILE)).unwrap()).unwrap();
    assert_eq!(saved["show_side"], true);
    assert_eq!(saved["side_fix_101"], true);
}

#[test]
fn a_saved_hidden_panel_stays_hidden_after_the_fix() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(FILE),
        r#"{"show_side":false,"side_fix_101":true}"#,
    )
    .unwrap();

    let prefs = Prefs::load(dir.path());
    assert!(!prefs.show_side);
    assert!(prefs.side_fix_101);
}

#[test]
fn saved_settings_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = Prefs {
        theme: "dark".into(),
        model: Some("chimera".into()),
        audio_model: Some("kokoro".into()),
        show_chats: false,
        show_side: true,
        side_fix_101: true,
        internet: true,
        tool: "audio".into(),
        audio_confirm_unload: Some(false),
        voice: VoicePrefs::default(),
        window: Some(WindowPrefs {
            width: 1280.0,
            height: 800.0,
            maximized: false,
        }),
        panes: PaneWidths {
            chats: Some(300.0),
            audio_left: Some(350.0),
            images_list: Some(250.0),
            chat_side: Some(360.0),
            audio_side: Some(370.0),
            images_side: Some(380.0),
            assistant_left: Some(500.0),
            assistant_side: None,
        },
        image_model: Some("z-image".into()),
        avatar: Some("Kyle".into()),
        avatar_paused: true,
        avatar_ignores_mouse: true,
        avatar_lighting: crate::avatar_lighting::Lighting::Solid,
        avatar_hands_off: true,
        avatar_personality_folded: true,
        avatar_background_folded: false,
        avatar_gestures_off: vec!["bow".into()],
        avatar_gesture_casts: [("Kyle".into(), "male".into())].into(),
        avatar_gestures_by: [("Kyle".into(), vec!["nod".into()])].into(),
        avatar_outfits: [("Kyle".into(), "Yoga".into())].into(),
    };
    prefs.save(dir.path());
    assert_eq!(Prefs::load(dir.path()), prefs);
}

#[test]
fn pane_widths_are_saved_and_broken_ones_ignored() {
    use crate::theme::{AUDIO_LEFT_MAX, AUDIO_LEFT_MIN, LEFT_WIDTH, SIDE_MAX, SIDE_MIN};
    let dir = tempfile::tempdir().unwrap();
    let settings = slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    };
    // A dragged width comes back after a restart.
    let mut state = GuiState::new(settings.clone());
    state.pane_widths.chats = Some(333.0);
    state.pane_widths.audio_left = Some(380.0);
    Prefs::capture(&state, &egui::Context::default()).save(dir.path());
    let mut restored = GuiState::new(settings.clone());
    Prefs::load(dir.path()).apply(&mut restored, &egui::Context::default());
    assert_eq!(restored.pane_widths.chats, Some(333.0));
    assert_eq!(restored.pane_widths.audio_left, Some(380.0));
    // Out-of-range or nonsense widths are dropped; the pane opens at the default.
    std::fs::write(
        dir.path().join(FILE),
        r#"{"panes":{"chats":5000.0,"audio_left":-3.0}}"#,
    )
    .unwrap();
    let mut broken = GuiState::new(settings.clone());
    Prefs::load(dir.path()).apply(&mut broken, &egui::Context::default());
    assert_eq!(broken.pane_widths, PaneWidths::default());
    std::fs::write(dir.path().join(FILE), r#"{"panes":{"chats":"wide"}}"#).unwrap();
    assert_eq!(Prefs::load(dir.path()), Prefs::default());
    // The left panes share one default, inside both panes' limits.
    assert_eq!(
        PaneWidths::open_width(None, SIDE_MIN, SIDE_MAX, LEFT_WIDTH),
        LEFT_WIDTH
    );
    assert_eq!(
        PaneWidths::open_width(None, AUDIO_LEFT_MIN, AUDIO_LEFT_MAX, LEFT_WIDTH),
        LEFT_WIDTH
    );
    assert_eq!(
        PaneWidths::open_width(Some(f32::NAN), SIDE_MIN, SIDE_MAX, LEFT_WIDTH),
        LEFT_WIDTH
    );
    assert_eq!(
        PaneWidths::open_width(Some(200.0), SIDE_MIN, SIDE_MAX, LEFT_WIDTH),
        200.0
    );
}

#[test]
fn audio_tool_is_kept_in_gui_settings() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), r#"{"tool":"audio"}"#).unwrap();
    let prefs = Prefs::load(dir.path());
    let saved = serde_json::to_value(prefs).unwrap();
    assert_eq!(saved["tool"], "audio");
}

#[test]
fn older_and_unknown_tool_values_default_to_chat() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), r#"{"theme":"dark"}"#).unwrap();
    let old = Prefs::load(dir.path());
    assert_eq!(old.tool, "chat");
    std::fs::write(dir.path().join(FILE), r#"{"tool":"video"}"#).unwrap();
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    });
    Prefs::load(dir.path()).apply(&mut state, &egui::Context::default());
    assert_eq!(state.tool, Tool::Chat);
}

#[cfg(feature = "audio")]
#[test]
fn the_last_tool_and_confirm_preference_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    });
    state.audio.enabled = true;
    state.audio.confirm_unload = false;
    state.select_tool(Tool::Audio);
    let prefs = Prefs::capture(&state, &egui::Context::default());
    prefs.save(dir.path());
    let mut restored = GuiState::new(state.settings.clone());
    restored.audio.enabled = true;
    Prefs::load(dir.path()).apply(&mut restored, &egui::Context::default());
    assert_eq!(restored.tool, Tool::Audio);
    assert!(!restored.audio.confirm_unload);
}

#[test]
fn one_unreadable_setting_does_not_take_the_others_along() {
    let dir = tempfile::tempdir().unwrap();
    let text = r#"{"theme":"dark","side_fix_101":true,"avatar":"Kiana","avatar_lighting":"from a newer version",
        "avatar_outfits":{"Kiana":"Angel","Kora":7},"voice":{"voice":"alba","silence_ms":"long"},
        "window":{"width":"wide"},"avatar_paused":true}"#;
    std::fs::write(dir.path().join(FILE), text).unwrap();
    let prefs = Prefs::load(dir.path());
    assert_eq!(prefs.avatar.as_deref(), Some("Kiana"));
    assert_eq!((prefs.theme.as_str(), prefs.avatar_paused), ("dark", true));
    assert_eq!(prefs.avatar_lighting, Default::default());
    assert_eq!(prefs.avatar_outfits.len(), 1);
    assert_eq!(prefs.avatar_outfits["Kiana"], "Angel");
    assert_eq!(
        (prefs.voice.voice.as_str(), prefs.voice.silence_ms),
        ("alba", 0)
    );
    assert_eq!(prefs.window, None);
    // What was there is kept, and the next start reads the same.
    let kept = std::fs::read_to_string(dir.path().join(KEPT)).unwrap();
    assert_eq!(kept, text);
    prefs.save(dir.path());
    assert_eq!(Prefs::load(dir.path()), prefs);
}
