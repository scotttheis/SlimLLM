//! The top bar (task 8.12): ribbon tabs, the open tab's strip of labelled groups, the Help
//! windows, and engine errors at the right.

use eframe::egui::{self, Button, Grid, RichText, Sense};

use crate::ribbon::{HelpPage, KEYS, RibbonTab};
use crate::state::{Action, GuiState};
use crate::theme;

/// Id of a tab, so tests can find and click it.
pub(crate) fn tab_id(tab: RibbonTab) -> egui::Id {
    egui::Id::unique(("ribbon-tab", tab))
}

/// Id of a ribbon button, by its label.
pub(crate) fn button_id(label: &str) -> egui::Id {
    egui::Id::unique(("ribbon-button", label))
}

/// The tab row, and under it the open tab's strip.
pub fn top_bar(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    #[cfg(feature = "audio")]
    if state.tool == crate::state::Tool::Audio {
        crate::audio_view::top_bar(ui, state, actions);
        return;
    }
    let indent = crate::view::center_indent(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SP1;
        let start = ui.cursor().left();
        crate::tool_switch::tool_selector(ui, state);
        // Chat / View / Help start above the feed and the box; Chat / Audio stay over the
        // left pane.
        ui.add_space((indent - (ui.cursor().left() - start)).max(theme::SP4));
        for tab in state.ribbon_tabs() {
            let response = crate::view_widgets::tab(ui, tab.label(), false);
            ui.interact(response.rect, tab_id(tab), Sense::hover());
            let menu = egui::Popup::menu(&response);
            if tab == RibbonTab::Tools {
                crate::idle_unload::tools_popup(menu, state, |ui, state| {
                    tools_menu(ui, state, actions);
                });
                continue;
            }
            menu.show(|ui| match tab {
                RibbonTab::Tools => {}
                RibbonTab::View => view_menu(ui, state),
                RibbonTab::Help => help_menu(ui, state),
            });
        }
        if let Some(error) = state.visible_model_list_error() {
            let color = theme::colors(ui).danger;
            ui.label(RichText::new(format!("Model list: {error}")).color(color));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            crate::view_widgets::side_toggle(ui, &mut state.show_side);
        });
    });
}

/// Which file .MD points to, and how long the model stays loaded.
fn tools_menu(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let file = state.switches.tools.agents_file.clone();
    match &file {
        Some(path) => ui.label(format!("Agents file: {}", path.display())),
        None => ui.label(theme::muted(ui, "No agents file chosen yet.")),
    };
    if item(ui, "Change file…", None) {
        actions.push(Action::PickAgentsFile);
    }
    let none = file.is_none().then_some("No file is chosen.");
    if item(ui, "Forget file", none) {
        state.forget_agents_file();
    }
    ui.separator();
    crate::idle_unload::keep_loaded_row(ui, state, crate::idle_unload::Tab::Chat);
    crate::release_all::menu_item(ui, state, actions);
}

/// A dropdown entry that closes the menu when clicked.
fn item(ui: &mut egui::Ui, label: &str, blocked: Option<&str>) -> bool {
    let response = ui
        .add_enabled(blocked.is_none(), Button::new(label).frame(false))
        .on_disabled_hover_text(blocked.unwrap_or_default());
    ui.interact(response.rect, button_id(label), Sense::hover());
    let clicked = response.clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn view_menu(ui: &mut egui::Ui, state: &mut GuiState) {
    let chats = if state.show_chats {
        "Hide chat history"
    } else {
        "Show chat history"
    };
    // The Assistant tab has the conversation where Chat has its history.
    if state.tool != crate::state::Tool::Assistant && item(ui, chats, None) {
        state.show_chats = !state.show_chats;
    }
    let side = if state.show_side {
        "Hide right bar"
    } else {
        "Show right bar"
    };
    if item(ui, side, None) {
        state.show_side = !state.show_side;
    }
    ui.separator();
    if item(ui, "Expand all tool calls", None) {
        state.ribbon.tools_open = Some(true);
    }
    if item(ui, "Collapse all tool calls", None) {
        state.ribbon.tools_open = Some(false);
    }
}

fn help_menu(ui: &mut egui::Ui, state: &mut GuiState) {
    if item(ui, "Keyboard shortcuts", None) {
        state.ribbon.help = Some(HelpPage::Keys);
    }
    if item(ui, "About", None) {
        state.ribbon.help = Some(HelpPage::About);
    }
}

/// The Help windows (Esc or the close button closes them).
pub fn help_window(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(page) = state.ribbon.help else {
        return;
    };
    if page == HelpPage::About {
        if !crate::view_about::show(ctx, state, actions) {
            state.ribbon.help = None;
            state.ribbon.about = Default::default();
            state.update.checked = None;
        }
        return;
    }
    let mut open = true;
    crate::view_dialog::window(
        ctx,
        "Keyboard shortcuts",
        &mut open,
        |window| window.resizable(false),
        |ui| {
            Grid::new("help-grid")
                .num_columns(3)
                .spacing(egui::vec2(theme::SP4, theme::SP2))
                .striped(false)
                .show(ui, |ui| {
                    for (key, place, what) in KEYS {
                        ui.label(crate::theme::strong(*key));
                        ui.label(theme::muted(ui, *place));
                        ui.label(*what);
                        ui.end_row();
                    }
                });
        },
    );
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.ribbon.help = None;
    }
}

#[cfg(test)]
#[path = "view_ribbon_tests.rs"]
mod tests;
