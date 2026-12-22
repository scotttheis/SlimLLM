use eframe::egui;
use slimllm_core::client::ClientSettings;

use super::*;

fn offer() -> Offer {
    Offer {
        version: "9.9.9".into(),
        notes: "Fixed things.".into(),
        page: String::new(),
        url: "http://127.0.0.1:1/u.zip".into(),
        bytes: 1,
        sha256: String::new(),
    }
}

#[test]
fn progress_and_the_result_move_the_card_along() {
    let mut update = UpdateState::default();
    assert!(!update.shown());
    update.on_reply(UpdateReply::Available(offer()));
    assert!(update.shown());
    // A late percentage must not turn the offer into a download.
    update.on_reply(UpdateReply::Percent(5));
    assert_eq!(update.phase, Phase::Offered);
    update.phase = Phase::Working(0);
    update.on_reply(UpdateReply::Percent(40));
    assert_eq!(update.phase, Phase::Working(40));
    update.on_reply(UpdateReply::Done(Err("no space".into())));
    assert_eq!(update.phase, Phase::Failed("no space".into()));
    update.on_reply(UpdateReply::Done(Ok(())));
    assert_eq!(update.phase, Phase::Installed);
}

#[test]
fn nothing_is_asked_for_until_the_button_is_pressed() {
    let ctx = egui::Context::default();
    let mut state = GuiState::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: None,
    });
    state.update.on_reply(UpdateReply::Available(offer()));
    let mut actions = Vec::new();
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            dialog(ui.ctx(), &mut state, &mut actions);
        })
        .drop_without_applying_deltas();
    }
    assert!(actions.is_empty());
    assert!(state.update.shown());
}
