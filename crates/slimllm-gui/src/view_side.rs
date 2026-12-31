//! The right panel "Model and settings": model picker with its state and Load / Unload,
//! then Tools and the chat's personality (in the Assistant tab: its character).

use eframe::egui::{self, Button, RichText};

use crate::state::{Action, GuiState, Tool};
use crate::theme;

#[path = "view_side_get.rs"]
mod get;
#[path = "view_side_hub.rs"]
mod hub;
#[path = "view_side_model.rs"]
mod model;
#[path = "view_side_pickers.rs"]
mod pickers;
use model::{load_buttons, model_picker, model_state, models_folder_note};
use pickers::prompt_picker;

pub fn side_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    actions.extend(state.load_after_get());
    // The user section is laid out first at the bottom; the rest fills the space above it and
    // scrolls when the window is short, so the two never overlap.
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        user_section(ui, state);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            // A solid bar (not egui's hover-only floating one) shows that settings
            // continue below when the window or an open ribbon leaves too little height.
            ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("side-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Room on the right so the scroll bar never sits on the cards.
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
        ui.label(theme::section(ui, "MODEL"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            model_state(ui, state);
        });
    });
    get::size_line(ui, state);
    card(ui, |ui| {
        model_picker(ui, state, actions);
        models_folder_note(ui, state);
        get::notes(ui, state, actions);
        load_buttons(ui, state, actions);
        if let Some(loaded) = state.unload_target()
            && state.settings.model.as_ref() != Some(&loaded)
        {
            // The status above is the chosen model's; say which model is in memory.
            ui.label(theme::muted(ui, format!("Loaded: {loaded}")));
        }
        if let Some(error) = state.visible_model_error().map(str::to_owned) {
            let color = theme::colors(ui).danger;
            ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
        }
    });
    get::progress_bar(ui, state);
    ui.add_space(theme::SP3);
    let assistant = state.tool == Tool::Assistant;
    // Tools sit high so Internet and CLI stay visible without scrolling in a short window.
    ui.label(theme::section(ui, "TOOLS"));
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if assistant {
                // Three buttons on one row at the usual width.
                ui.spacing_mut().button_padding.x = theme::SP2;
            }
            crate::view_tools::internet_button(ui, state);
            if assistant {
                crate::view_switches::assistant_button(ui, state);
            } else {
                cli_button(ui, state, actions);
            }
            crate::view_switches::md_button(ui, state, actions);
        });
        match state.cli_note.as_ref().filter(|_| !assistant) {
            Some(Ok(note)) => {
                ui.label(theme::muted(ui, note.clone()));
            }
            Some(Err(error)) => {
                let color = theme::colors(ui).danger;
                ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
            }
            None => {}
        }
        #[cfg(feature = "voice")]
        crate::view_voice::voice_section(ui, state, actions);
    });
    ui.add_space(theme::SP3);
    let open = if assistant {
        let folded = &mut state.avatar.personality_folded;
        fold(ui, "PERSONALITY", personality_id(), folded)
    } else {
        ui.label(theme::section(ui, "PERSONALITY"));
        true
    };
    if open {
        card(ui, |ui| {
            if assistant {
                crate::avatar_pick::picker(ui, state, actions);
                ui.add_space(theme::SP1);
                crate::avatar_personality::picker(ui, state);
                ui.add_space(theme::SP1);
                crate::avatar_pick::pause(ui, state);
                return;
            }
            prompt_picker(ui, state);
            ui.add_space(theme::SP1);
            crate::view_presets::presets_dropdown(ui, state, actions);
        });
    }
    if assistant {
        ui.add_space(theme::SP3);
        crate::background_ui::section(ui, state);
        ui.add_space(theme::SP2);
    }
    ui.add_space(theme::SP2);
}

pub(crate) fn cli_button_id() -> egui::Id {
    egui::Id::unique("slimllm-cli-button")
}

/// Opens the chosen model in a terminal window with full access to this computer.
fn cli_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.can_open_cli {
        return;
    }
    let button = ui.add(Button::new("CLI")).on_hover_text(
        "Open this model in a terminal with FULL ACCESS: it can read, change and delete \
         files and run any command without asking.",
    );
    ui.interact(button.rect, cli_button_id(), egui::Sense::hover());
    if button.clicked() {
        state.cli_note = None;
        let agents = state
            .switches
            .md
            .then(|| state.switches.tools.agents_file.clone())
            .flatten();
        actions.push(Action::OpenCli(state.settings.model.clone(), agents));
    }
}

pub(crate) fn personality_id() -> egui::Id {
    egui::Id::unique("slimllm-personality-group")
}

/// A group's heading that shows and hides it. Returns whether the group is open.
pub(crate) fn fold(ui: &mut egui::Ui, name: &str, id: egui::Id, folded: &mut bool) -> bool {
    let row = ui.horizontal(|ui| {
        let size = egui::Vec2::splat(10.0);
        let (mark, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        // Drawn: the app's font has no small triangles.
        let (c, r) = (mark.center(), 4.0);
        let points = if *folded {
            [(-0.6, -1.0), (0.8, 0.0), (-0.6, 1.0)]
        } else {
            [(-1.0, -0.6), (1.0, -0.6), (0.0, 0.8)]
        };
        ui.painter().add(egui::Shape::convex_polygon(
            points.map(|(x, y)| c + r * egui::vec2(x, y)).to_vec(),
            theme::colors(ui).accent,
            egui::Stroke::NONE,
        ));
        ui.label(theme::section(ui, name));
        ui.add_space(ui.available_width());
    });
    let tip = if *folded { "Show" } else { "Hide" };
    if ui
        .interact(row.response.rect, id, egui::Sense::click())
        .on_hover_text(tip)
        .clicked()
    {
        *folded = !*folded;
    }
    !*folded
}

/// One group of settings on a raised card, full panel width.
pub(crate) fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        contents(ui);
    });
}

/// Your name: shown above your messages in the chat and used in exports.
fn user_section(ui: &mut egui::Ui, state: &mut GuiState) {
    // Bottom-up layout: the first widget added sits lowest. Settings go here.
    if crate::view_widgets::theme_row(ui) {
        state.pane_reset.push(match state.tool {
            Tool::Assistant => slimllm_core::panes::PaneTab::Assistant,
            _ => slimllm_core::panes::PaneTab::Chat,
        });
    }
    let before = state.export.user_name.clone();
    ui.add(
        egui::TextEdit::singleline(&mut state.export.user_name)
            .hint_text(crate::export::DEFAULT_USER_NAME)
            .desired_width(f32::INFINITY),
    );
    ui.label(theme::section(ui, "YOU"));
    ui.separator();
    if before != state.export.user_name {
        state.save_export_prefs();
    }
}

/// Where tests find the model list's id and the button's place.
#[cfg(test)]
pub(crate) fn test_popup_id_key() -> egui::Id {
    egui::Id::unique("test-model-picker-popup")
}
