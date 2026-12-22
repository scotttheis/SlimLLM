//! The first-run panel (task 18.1): what SlimLLM still needs to chat (the engine), one Download
//! button, and plain-words progress. It sits under the top bar, like the engine notice, and goes
//! away once the engine is there. Choosing and getting a model happens in the Chat card.

use eframe::egui::{self, ProgressBar, RichText};
use slimllm_core::setup::{EngineSource, runtime_help, size_words};

use crate::setup_ui::{SetupAction, SetupUi};
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) fn download_id() -> egui::Id {
    egui::Id::unique("setup-download")
}

pub(crate) fn dismiss_id() -> egui::Id {
    egui::Id::unique("setup-dismiss")
}

pub(crate) fn panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.setup.shown() {
        return;
    }
    egui::Panel::top("setup")
        .frame(theme::panel_frame(ui))
        .show(ui, |ui| {
            theme::card_frame(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                contents(ui, state, actions);
            });
        });
}

fn contents(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let setup = &mut state.setup;
    ui.horizontal(|ui| {
        ui.label(theme::title("Let's get SlimLLM ready to chat"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !setup.running {
                let button = ui.button("Not now");
                ui.interact(button.rect, dismiss_id(), egui::Sense::hover());
                if button.clicked() {
                    setup.hidden = true;
                }
            }
        });
    });
    ui.add_space(theme::SP1);
    engine_line(ui, setup);
    ui.add_space(theme::SP1);
    if setup.running {
        progress(ui, setup, actions);
        return;
    }
    if let Some(error) = &setup.error {
        let color = theme::colors(ui).danger;
        ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
    }
    if let Some(action) = setup.start_action() {
        let label = format!("Download ({})", size_words(setup.download_bytes()));
        let button = ui.add(theme::primary_button(ui, label));
        ui.interact(button.rect, download_id(), egui::Sense::hover());
        if button.clicked() {
            setup.started();
            actions.push(Action::Setup(action));
        }
        ui.label(theme::muted(
            ui,
            "The engine comes from the official llama.cpp page, is checked, and works offline \
             afterwards. Chat models are chosen and downloaded in the Chat list.",
        ));
    }
}

fn engine_line(ui: &mut egui::Ui, setup: &SetupUi) {
    let Some(status) = &setup.status else {
        return;
    };
    let text = match status.engine {
        EngineSource::Installed | EngineSource::Config => "✓ Chat engine: ready".to_owned(),
        EngineSource::Missing if status.engine_download_available => format!(
            "• The chat engine (llama.cpp, {})",
            size_words(status.engine_download_bytes)
        ),
        EngineSource::Missing => "• The chat engine has no ready-made download for this \
                                  computer: set [engine] command in the config to llama-server."
            .to_owned(),
    };
    ui.label(text);
    if let Some(help) = runtime_help(&status.runtime_missing) {
        let color = theme::colors(ui).danger;
        ui.label(RichText::new(help).size(theme::TEXT_SMALL).color(color));
    }
}

fn progress(ui: &mut egui::Ui, setup: &SetupUi, actions: &mut Vec<Action>) {
    let (words, fraction) = match &setup.step {
        Some(step) => {
            let p = &step.progress;
            #[allow(clippy::cast_precision_loss)]
            let fraction = if p.bytes_total == 0 {
                0.0
            } else {
                p.bytes_done as f32 / p.bytes_total as f32
            };
            (step.words(), fraction)
        }
        None => ("Starting the download…".to_owned(), 0.0),
    };
    ui.label(words);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 90.0).max(120.0);
        ui.add(
            ProgressBar::new(fraction)
                .desired_width(width)
                .show_percentage(),
        );
        if ui.add(theme::danger_button(ui, "Cancel")).clicked() {
            actions.push(Action::Setup(SetupAction::Cancel));
        }
    });
}
