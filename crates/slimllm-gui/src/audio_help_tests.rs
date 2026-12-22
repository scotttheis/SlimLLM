//! Headless rendering checks for the Audio Help page.

use eframe::egui;

use super::{help_item_id, show};

#[test]
fn audio_help_renders_existing_audio_keys_and_the_short_tutorial() {
    let context = egui::Context::default();
    context
        .run_ui(egui::RawInput::default(), show)
        .drop_without_applying_deltas();

    for item in [
        "Audio Help",
        "Ctrl+S",
        "Ctrl-click",
        "Shift-click",
        "Open a book",
        "Add narrators",
        "Assign a narrator",
        "Generate",
        "Export",
    ] {
        assert!(
            context.read_response(help_item_id(item)).is_some(),
            "Audio Help should render {item}"
        );
    }
    assert!(
        context
            .read_response(help_item_id("Space for play/pause"))
            .is_none(),
        "Audio Help does not invent a Space play/pause shortcut"
    );
}
