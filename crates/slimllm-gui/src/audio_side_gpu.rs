//! Under Audio's "Run on" choice (task 18.5): when GPU is chosen and NVIDIA's libraries for it
//! are not on this computer, one line says so with a Download button, then shows the download's
//! progress. The work is a setup job (`backend_setup.rs`, `slimllm_core::setup::install_cuda`).

use eframe::egui::{self, ProgressBar, RichText};
use slimllm_audio::traits::Device;
use slimllm_core::setup::size_words;

use crate::setup_ui::SetupAction;
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) fn download_id() -> egui::Id {
    egui::Id::unique("audio-gpu-download")
}

pub(crate) fn gpu_libraries(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let setup = &mut state.setup;
    if setup.audio_gpu_job && setup.running {
        progress(ui, setup.step.as_ref(), actions);
        return;
    }
    if state.audio.device != Device::Gpu {
        return;
    }
    let Some(bytes) = setup.audio_gpu_offer() else {
        return;
    };
    ui.label(theme::muted(
        ui,
        "The graphics card needs NVIDIA's speech libraries, a one-time download. The CPU \
         works without them.",
    ));
    if setup.audio_gpu_job
        && let Some(error) = &setup.error
    {
        let color = theme::colors(ui).danger;
        ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
    }
    let busy = setup.running;
    let label = format!("Download ({})", size_words(bytes));
    let button = ui
        .add_enabled(!busy, egui::Button::new(label))
        .on_hover_text("From NVIDIA's own download site, checked, and kept for offline use")
        .on_disabled_hover_text("Another setup download is running");
    ui.interact(button.rect, download_id(), egui::Sense::hover());
    if button.clicked() {
        setup.started_audio_gpu();
        actions.push(Action::Setup(SetupAction::AudioGpu));
    }
}

fn progress(
    ui: &mut egui::Ui,
    step: Option<&slimllm_core::setup::Step>,
    actions: &mut Vec<Action>,
) {
    let (words, fraction) = step.map_or_else(
        || ("Starting the download…".to_owned(), 0.0),
        |step| {
            let p = &step.progress;
            #[allow(clippy::cast_precision_loss)]
            let fraction = if p.bytes_total == 0 {
                0.0
            } else {
                p.bytes_done as f32 / p.bytes_total as f32
            };
            (step.words(), fraction)
        },
    );
    ui.label(theme::muted(ui, words));
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 80.0).max(80.0);
        ui.add(
            ProgressBar::new(fraction)
                .desired_width(width)
                .show_percentage(),
        );
        if ui.small_button("Cancel").clicked() {
            actions.push(Action::Setup(SetupAction::Cancel));
        }
    });
}
