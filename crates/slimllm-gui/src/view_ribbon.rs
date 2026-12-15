//! The top bar (task 8.12): ribbon tabs, the open tab's strip of labelled groups, the Help
//! windows, and engine errors at the right.

use eframe::egui::{self, Button, Grid, RichText, Sense};

use crate::attach::PickKind;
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
        #[cfg(feature = "audio")]
        crate::audio_view::tool_selector(ui, state);
        // Chat / View / Help start above the feed and the box; Chat / Audio stay over the
        // left pane.
        ui.add_space((indent - (ui.cursor().left() - start)).max(theme::SP4));
        for tab in state.ribbon_tabs() {
            let response = crate::view_widgets::tab(ui, tab.label(), false);
            ui.interact(response.rect, tab_id(tab), Sense::hover());
            egui::Popup::menu(&response).show(|ui| match tab {
                RibbonTab::Mcp => mcp_menu(ui, state, actions),
                RibbonTab::View => view_menu(ui, state),
                RibbonTab::Help => help_menu(ui, state),
            });
        }
        if let Some(error) = state.visible_model_list_error() {
            let color = theme::colors(ui).danger;
            ui.label(RichText::new(format!("Model list: {error}")).color(color));
        }
    });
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

fn mcp_menu(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if item(ui, "Servers and tools", None) {
        actions.push(state.open_mcp_window());
    }
    let rows = state.tools.rows();
    let summary = format!("Tools on ({}/{})", state.tools.enabled_count(), rows.len());
    ui.menu_button(summary, |ui| {
        if rows.is_empty() {
            ui.label("No tools are ready.");
        }
        for (name, description) in rows {
            let mut on = !state.tools.disabled.contains(&name);
            if ui
                .checkbox(&mut on, &name)
                .on_hover_text(description)
                .changed()
            {
                state.tools.toggle(&name);
            }
        }
    });
    ui.separator();
    let ready = (!state.tools.started).then_some("No MCP servers are ready.");
    if item(ui, "Attach resource", ready) {
        state.open_pick(PickKind::Resources);
    }
    if item(ui, "Insert prompt", ready) {
        state.open_pick(PickKind::Prompts);
    }
    ui.separator();
    if item(ui, "Expand all", None) {
        state.ribbon.tools_open = Some(true);
    }
    if item(ui, "Collapse all", None) {
        state.ribbon.tools_open = Some(false);
    }
}

fn view_menu(ui: &mut egui::Ui, state: &mut GuiState) {
    let chats = if state.show_chats {
        "Hide chat history"
    } else {
        "Show chat history"
    };
    if item(ui, chats, None) {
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
pub fn help_window(ctx: &egui::Context, state: &mut GuiState) {
    let Some(page) = state.ribbon.help else {
        return;
    };
    let title = match page {
        HelpPage::Keys => "Keyboard shortcuts",
        HelpPage::About => "About SlimLLM",
    };
    let mut open = true;
    crate::view_dialog::window(
        ctx,
        title,
        &mut open,
        |window| window.resizable(false),
        |ui| {
            Grid::new("help-grid")
                .num_columns(3)
                .spacing(egui::vec2(theme::SP4, theme::SP2))
                .striped(false)
                .show(ui, |ui| match page {
                    HelpPage::Keys => {
                        for (key, place, what) in KEYS {
                            ui.label(crate::theme::strong(*key));
                            ui.label(theme::muted(ui, *place));
                            ui.label(*what);
                            ui.end_row();
                        }
                    }
                    HelpPage::About => {
                        for (label, value) in state.about_rows() {
                            ui.label(theme::muted(ui, label));
                            ui.label(value);
                            ui.end_row();
                        }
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
