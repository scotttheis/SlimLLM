use super::*;

#[test]
fn another_programs_hold_is_asked_about_before_it_is_broken() {
    let mut state = GuiState::new(slimllm_core::client::ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    });
    state.on_released(Released::Ask("held".into()));
    assert_eq!(state.ribbon.release, Notice::Ask("held".into()));
    state.on_released(Released::Done("freed".into()));
    assert_eq!(state.ribbon.release, Notice::Told("freed".into()));
}
