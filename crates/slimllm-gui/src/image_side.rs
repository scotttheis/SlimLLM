//! Images' right bar, laid out like Audio's and Chat's "Model and settings": the title, the
//! state top right, one card with the picture model drop-down and Load / Unload / Refresh /
//! Folder controls, then Light | Dark at the bottom. Draws only from state; asks
//! for work with actions.

use eframe::egui::{self, ProgressBar, RichText};
use slimllm_core::setup::size_words;
use slimllm_image::ops_types::State as ImageStatusState;

use crate::hub_state::HubAction;
use crate::image_state::Missing;
use crate::setup_ui::SetupAction;
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) fn picker_id() -> egui::Id {
    egui::Id::unique("image-model-picker-box")
}

pub(crate) fn model_id(id: &str) -> egui::Id {
    egui::Id::unique(("image-model", id))
}

pub fn side_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        if crate::view_widgets::theme_row(ui) {
            state.pane_reset.push(slimllm_core::panes::PaneTab::Images);
        }
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("image-side-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(egui::Margin {
                            right: theme::SP3 as i8,
                            ..Default::default()
                        })
                        .show(ui, |ui| settings(ui, state, actions));
                });
        });
    });
}

fn settings(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.label(theme::title("Model and settings"));
    ui.add_space(theme::SP2);
    ui.horizontal(|ui| {
        ui.label(theme::section(ui, "PICTURE MODEL"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            model_state(ui, state);
        });
    });
    theme::card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        models::picker(ui, state, actions);
        load::load_buttons(ui, state, actions);
        crate::idle_unload::keep_loaded_row(ui, state, crate::idle_unload::Tab::Images);
        missing_parts(ui, state, actions);
    });
    ui.add_space(theme::SP2);
}

/// The model download running for Images, as (done, total) bytes.
fn model_download(state: &GuiState) -> Option<(u64, u64)> {
    rows(state)
        .iter()
        .find_map(|model| state.hub.downloading.get(&model.id).copied())
        .or_else(|| {
            state
                .hub
                .downloading
                .get(crate::image_improve::MODEL_ID)
                .copied()
        })
}

/// An install for Images is running (setup job or model download).
fn installing(state: &GuiState) -> bool {
    (state.setup.image_job && state.setup.running)
        || model_download(state).is_some()
        || state.image.load_after_install.is_some()
}

/// Why the state word has its color (the same four as Audio's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StateTone {
    Ok,
    Working,
    Off,
    Quiet,
}

/// The state of Images as a word and the reason for its color.
pub(crate) fn state_word(state: &GuiState) -> (String, StateTone) {
    let image = &state.image;
    match image.status.state {
        ImageStatusState::Working => return ("Making a picture".into(), StateTone::Working),
        ImageStatusState::Releasing => return ("Freeing the card".into(), StateTone::Working),
        ImageStatusState::Loading => return ("Loading...".into(), StateTone::Working),
        ImageStatusState::Idle => {}
    }
    if installing(state) {
        return ("Installing...".into(), StateTone::Working);
    }
    if !image.enabled {
        return ("Not set up".into(), StateTone::Quiet);
    }
    if image.loaded() {
        return ("Loaded".into(), StateTone::Ok);
    }
    let missing = image.missing();
    if missing.is_empty() {
        return ("Not loaded".into(), StateTone::Off);
    }
    let words: Vec<_> = missing.iter().map(|m| m.word()).collect();
    (format!("Missing: {}", words.join(", ")), StateTone::Off)
}

#[path = "image_side_models.rs"]
mod models;
use models::{chosen, rows};

#[path = "image_side_load.rs"]
mod load;
#[cfg(test)]
pub(crate) use load::{load_id, unload_id};

fn model_state(ui: &mut egui::Ui, state: &GuiState) {
    let colors = theme::colors(ui);
    let (word, tone) = state_word(state);
    let color = match tone {
        StateTone::Ok => colors.ok,
        StateTone::Working => colors.warn,
        StateTone::Off => colors.danger,
        StateTone::Quiet => colors.muted,
    };
    // Right to left: the word first, then the spinner on its left.
    let mut text = RichText::new(word).color(color);
    if tone == StateTone::Working {
        text = text.strong();
    }
    ui.label(text);
    if tone == StateTone::Working {
        ui.spinner();
    }
}

/// What is missing to make pictures, in plain words.
fn missing_parts(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.image.enabled {
        return;
    }
    if state.setup.image_job && state.setup.running {
        let step = state.setup.step.clone();
        setup_progress(ui, state, step.as_ref(), actions);
        return;
    }
    if let Some((done, total)) = model_download(state) {
        model_progress(ui, state, done, total, actions);
        return;
    }
    if state.image.load_after_install.is_some() {
        ui.add_space(theme::SP1);
        ui.label(theme::muted(ui, "Waiting for the picture model list…"));
        return;
    }
    let missing = state.image.missing();
    if missing.is_empty() {
        return;
    }
    ui.add_space(theme::SP1);
    let rows = rows(state);
    let model = chosen(state, &rows).and_then(|id| rows.into_iter().find(|row| row.id == id));
    for part in &missing {
        let (words, bytes) = match part {
            Missing::Engine => (
                "The picture engine is not installed",
                state.image.engine_bytes,
            ),
            Missing::Cuda => (
                "NVIDIA's graphics card libraries are missing",
                state.setup.audio_gpu_offer().unwrap_or(0),
            ),
            Missing::Model => (
                "The picture model is not on this PC",
                model.as_ref().map_or(0, |m| m.bytes),
            ),
        };
        let line = if bytes > 0 {
            format!("{words} ({}).", size_words(bytes))
        } else {
            format!("{words}.")
        };
        ui.label(theme::muted(ui, line));
    }
    let error = state
        .image
        .error
        .as_ref()
        .or(if state.setup.image_job {
            state.setup.error.as_ref()
        } else {
            None
        })
        .or(state.hub.last_error.as_ref());
    if let Some(error) = error {
        let color = theme::colors(ui).danger;
        ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
    }
}

fn setup_progress(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    step: Option<&slimllm_core::setup::Step>,
    actions: &mut Vec<Action>,
) {
    let (words, fraction) = step.map_or_else(
        || ("Starting the download…".to_owned(), 0.0),
        |step| {
            (
                step.words(),
                fraction(step.progress.bytes_done, step.progress.bytes_total),
            )
        },
    );
    bar(ui, &words, fraction, || {
        state.image.load_after_install = None;
        actions.push(Action::Setup(SetupAction::Cancel));
    });
}

fn model_progress(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    done: u64,
    total: u64,
    actions: &mut Vec<Action>,
) {
    let id = rows(state)
        .into_iter()
        .find(|row| state.hub.downloading.contains_key(&row.id))
        .map(|row| row.id)
        .or_else(|| Some(crate::image_improve::MODEL_ID.to_owned()));
    let words = if id.as_deref() == Some(crate::image_improve::MODEL_ID) {
        "Downloading the Improve model…"
    } else {
        "Downloading the picture model…"
    };
    bar(ui, words, fraction(done, total), || {
        if let Some(id) = id {
            if state.image.load_after_install.as_deref() == Some(id.as_str()) {
                state.image.load_after_install = None;
            }
            actions.push(Action::Hub(HubAction::Cancel(id)));
        }
    });
}

#[allow(clippy::cast_precision_loss)]
fn fraction(done: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        done.min(total) as f32 / total as f32
    }
}

fn bar(ui: &mut egui::Ui, words: &str, fraction: f32, cancel: impl FnOnce()) {
    ui.add_space(theme::SP1);
    ui.label(theme::muted(ui, words));
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 80.0).max(80.0);
        ui.add(
            ProgressBar::new(fraction)
                .desired_width(width)
                .show_percentage(),
        );
        if ui.small_button("Cancel").clicked() {
            cancel();
        }
    });
}

#[cfg(test)]
#[path = "image_side_tests.rs"]
mod tests;
