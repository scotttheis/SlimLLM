//! Audio's top-bar menus, book view, lease banner and GPU confirmation modal.

use eframe::egui::{self, Button, Key, RichText, Sense};

use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::audio_state::{AudioRibbonTab, AudioState};
use crate::state::{Action, GuiState, Tool};
use crate::theme;

pub(crate) fn tool_id(tool: Tool) -> egui::Id {
    egui::Id::unique(("tool-switch", tool.preference_name()))
}

pub(crate) fn tab_id(tab: AudioRibbonTab) -> egui::Id {
    egui::Id::unique(("audio-ribbon-tab", tab))
}

pub(crate) fn modal_heading_id() -> egui::Id {
    egui::Id::unique("audio-confirm-heading")
}

pub(crate) fn release_id() -> egui::Id {
    egui::Id::unique("audio-chat-release")
}

pub(crate) fn release_error_id() -> egui::Id {
    egui::Id::unique("audio-chat-release-error")
}

pub(crate) fn reload_id(model: &str) -> egui::Id {
    egui::Id::unique(("audio-chat-reload", model))
}

/// The Chat / Audio / Images switch, listing only the tools this window has; hidden when Chat
/// is the only one.
pub(crate) fn tool_selector(ui: &mut egui::Ui, state: &mut GuiState) {
    let mut tools = vec![(Tool::Chat, "Chat")];
    if state.audio.enabled {
        tools.push((Tool::Audio, "Audio"));
    }
    if state.image.enabled {
        tools.push((Tool::Images, "Images"));
    }
    if tools.len() < 2 {
        return;
    }
    let items: Vec<(&str, bool)> = tools
        .iter()
        .map(|&(tool, label)| (label, state.tool == tool))
        .collect();
    let clicked = crate::view_widgets::segmented(ui, &items);
    for (&(tool, _), response) in tools.iter().zip(&clicked) {
        ui.interact(response.rect, tool_id(tool), Sense::hover());
        if response.clicked() {
            state.select_tool(tool);
        }
    }
    crate::view_widgets::bar_divider(ui);
}

pub fn top_bar(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let indent = crate::view::center_indent(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SP1;
        let start = ui.cursor().left();
        tool_selector(ui, state);
        // The tabs start above the book; Chat / Audio stay over the left pane.
        ui.add_space((indent - (ui.cursor().left() - start)).max(theme::SP4));
        // Dropdown menus, as in Chat.
        for tab in AudioState::tabs() {
            let response = crate::view_widgets::tab(ui, tab.label(), false);
            ui.interact(response.rect, tab_id(tab), Sense::hover());
            egui::Popup::menu(&response).show(|ui| match tab {
                AudioRibbonTab::Tools => tools_menu(ui, state, actions),
                AudioRibbonTab::View => view_menu(ui, state),
                AudioRibbonTab::Help => help_menu(ui, state),
            });
        }
        if let Some(note) =
            crate::audio_saved_view::tools_note(&state.audio.saved_books, &state.audio.words)
        {
            ui.label(theme::muted(ui, note));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            crate::view_widgets::side_toggle(ui, &mut state.show_side);
        });
    });
}

pub(crate) fn menu_item_id(label: &str) -> egui::Id {
    egui::Id::unique(("audio-menu-item", label))
}

fn view_menu(ui: &mut egui::Ui, state: &mut GuiState) {
    let side = if state.show_side {
        "Hide right bar"
    } else {
        "Show right bar"
    };
    if crate::audio_saved_view::item(ui, side, menu_item_id(side), None) {
        state.show_side = !state.show_side;
    }
}

fn help_menu(ui: &mut egui::Ui, state: &mut GuiState) {
    if crate::audio_saved_view::item(ui, "Quick start", menu_item_id("Quick start"), None) {
        state.audio.help_open = true;
    }
    if crate::audio_saved_view::item(ui, "About", menu_item_id("About"), None) {
        state.ribbon.help = Some(crate::ribbon::HelpPage::About);
    }
}

/// Help > Quick start: the Audio help page in its own window (Esc or the close button).
fn help_window(ctx: &egui::Context, state: &mut GuiState) {
    if !state.audio.help_open {
        return;
    }
    let mut open = true;
    crate::view_dialog::window(
        ctx,
        "Audio quick start",
        &mut open,
        |window| window.resizable(false),
        crate::audio_help::show,
    );
    if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.audio.help_open = false;
    }
}

pub fn central(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if ui.input(|input| input.modifiers.ctrl && input.key_pressed(Key::S))
        && let Some(action) = state.audio.handle_save_shortcut(true, true)
    {
        actions.push(action);
    }
    // The tabs above start where the book does.
    crate::view::remember_center_left(ui.ctx(), ui.max_rect().left() + theme::SP4);
    egui::Frame::new()
        .fill(theme::colors(ui).canvas)
        .inner_margin(egui::Margin::symmetric(theme::SP4 as i8, theme::SP3 as i8))
        .show(ui, |ui| {
            crate::audio_book_view::show(ui, state, actions);
        });
    let ctx = ui.ctx().clone();
    crate::audio_narr_view::manage_window(&ctx, state, actions);
    help_window(&ctx, state);
    let generating = state.audio.generating || state.audio.generation.worker_active();
    let exporting = state.audio.generation.exporting();
    let mut word_actions = Vec::new();
    crate::audio_words_view::window(
        &ctx,
        &mut state.audio.words,
        generating,
        exporting,
        exporting,
        &mut word_actions,
    );
    for word_action in word_actions {
        if let Some(action) = state.audio.request_word_action(word_action) {
            actions.push(action);
        }
    }
}

fn tools_menu(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let save_block = state
        .audio
        .busy
        .then_some("Wait for the current Audio operation");
    let open_block = blocked_reason(&state.audio, GuardedOperation::OpenSavedBook);
    let word_block = blocked_reason(&state.audio, GuardedOperation::WordReplacer);
    let guards = crate::audio_saved_view::ToolsGuards {
        save: save_block,
        open: open_block,
        words: word_block,
    };
    let mut saved_actions = Vec::new();
    let mut word_actions = Vec::new();
    crate::audio_saved_view::tools_menu(
        ui,
        &mut state.audio.saved_books,
        &mut state.audio.words,
        state.audio.book.session.is_some(),
        guards,
        &mut saved_actions,
        &mut word_actions,
    );
    for saved_action in saved_actions {
        if let Some(action) = state.audio.dispatch_saved_book_action(saved_action) {
            actions.push(action);
        }
    }
    for word_action in word_actions {
        if let Some(action) = state.audio.request_word_action(word_action) {
            actions.push(action);
        }
    }
    // The right bar hides narrators the loaded model cannot speak, so this is the way in.
    if crate::audio_saved_view::item(
        ui,
        "Manage Narrators…",
        crate::audio_narr_view_ids::manage_menu_id(),
        None,
    ) {
        state.audio.narrators.manager_open = true;
    }
}

pub fn chat_lease_banner(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let pictures = state.own_images_lease();
    let held = match state.pictures_hold_card() {
        Some(reason) if pictures => Some(reason.to_owned()),
        _ => state.chat_lease_reason(),
    };
    let Some(message) = held else {
        if state.audio.lease.is_none() {
            reload_buttons(ui, state, actions);
        }
        return;
    };
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(theme::SP4 as i8, theme::SP3 as i8))
        .show(ui, |ui| {
            crate::view_widgets::notice(ui, crate::view_widgets::Tone::Warn, |ui| {
                ui.horizontal(|ui| {
                    ui.label(message);
                    let painting = pictures && state.image.unload_blocked().is_some();
                    let blocked = state.audio.busy || state.audio.generating || painting;
                    let reason = if painting {
                        state.image.unload_blocked().unwrap_or_default()
                    } else if state.audio.generating {
                        "Pause generation first"
                    } else if state.audio.busy {
                        "Please wait for the current Audio operation."
                    } else {
                        "Give the GPU back to Chat and API clients."
                    };
                    let release = ui
                        .add_enabled(!blocked, Button::new("Release"))
                        .on_hover_text(reason);
                    ui.interact(release.rect, release_id(), Sense::hover());
                    if release.clicked() {
                        if pictures {
                            let unload = crate::image_state::ImageAction::Unload;
                            actions.push(Action::Image(unload));
                        } else if let Some(action) = state.audio.request_release() {
                            actions.push(action);
                        }
                    }
                });
                if let Some(error) = state.audio.error.as_deref() {
                    let response = ui.label(RichText::new(error).color(theme::colors(ui).danger));
                    ui.interact(response.rect, release_error_id(), Sense::hover());
                }
            });
        });
    if state.audio.lease.is_none() && !state.audio.busy && !state.audio.generating {
        reload_buttons(ui, state, actions);
    }
}

fn reload_buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    for model in state.audio.previous_models.clone() {
        let label = format!("Reload {model}");
        let response = ui.button(&label);
        ui.interact(response.rect, reload_id(&model), Sense::hover());
        if response.clicked()
            && let Some(action) = state.request_reload_chat_model(&model)
        {
            actions.push(action);
        }
    }
}

pub fn confirm_modal(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(modal) = state.audio.confirm_modal.as_ref() else {
        return;
    };
    let (audio_model, chat_model, mut dont_ask_again) = (
        modal.audio_model.clone(),
        modal.chat_model.clone(),
        modal.dont_ask_again,
    );
    let mut choice = None;
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("audio-confirm-unload"));
    let response = modal.show(ctx, |ui| {
        ui.set_max_width(480.0);
        let heading = crate::view_dialog::heading(ui, "Load Audio model?");
        ui.interact(heading.rect, modal_heading_id(), Sense::hover());
        ui.label(format!(
            "Loading {audio_model} unloads {chat_model} from Chat. Chat and API clients pause until you unload it."
        ));
        ui.add_space(crate::theme::SP1);
        ui.checkbox(&mut dont_ask_again, "Don't ask again");
        use crate::view_dialog::Kind;
        let clicked =
            crate::view_dialog::buttons(ui, &[("Cancel", Kind::Plain), ("Load", Kind::Primary)]);
        if clicked[1].clicked() {
            choice = Some(true);
        }
        if clicked[0].clicked() {
            choice = Some(false);
        }
    });
    match choice {
        Some(true) => {
            if let Some(modal) = state.audio.confirm_modal.as_mut() {
                modal.dont_ask_again = dont_ask_again;
            }
            actions.extend(state.audio.confirm_load());
        }
        Some(false) => state.audio.cancel_confirm(),
        None if response.should_close() => state.audio.cancel_confirm(),
        None => {}
    }
}

#[cfg(test)]
#[path = "audio_view_tests.rs"]
mod tests;
