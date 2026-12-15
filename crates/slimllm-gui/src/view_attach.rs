//! Resource and prompt pickers (task 8.8) and the attachments waiting for the next message.

use eframe::egui::{self, RichText, ScrollArea};

use crate::attach::PickKind;
use crate::state::{Action, GuiState};
use crate::theme;

/// The attachments that go with the next message, under the input box (Attach resource and
/// Insert prompt are on the ribbon's MCP tab).
pub fn attach_row(ui: &mut egui::Ui, state: &mut GuiState) {
    if state.attachments.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        let mut remove = None;
        for (i, attachment) in state.attachments.iter().enumerate() {
            let kib = (attachment.text.len() as u64).div_ceil(1024);
            if ui
                .small_button(format!("x {} ({kib} KiB)", attachment.uri))
                .on_hover_text("Attached to your next message; click to remove.")
                .clicked()
            {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            state.attachments.remove(i);
        }
    });
}

/// The picker window; choosing an item reads the resource or gets the prompt.
pub fn pick_window(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(pick) = &state.pick else {
        return;
    };
    let title = match pick.kind {
        PickKind::Resources => "Attach an MCP resource",
        PickKind::Prompts => "Insert an MCP prompt",
    };
    let mut open = true;
    crate::view_dialog::window(
        ctx,
        title,
        &mut open,
        |window| window.default_width(520.0),
        |ui| contents(ui, state, actions),
    );
    if !open {
        state.pick = None;
    }
}

fn contents(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(pick) = state.pick.as_mut() else {
        return;
    };
    if let Some(error) = &pick.error {
        ui.label(RichText::new(error).color(theme::colors(ui).danger));
    }
    if let Some((index, values)) = pick.form.as_mut() {
        ui.label(crate::theme::strong(pick.items[*index].label()));
        egui::Grid::new("pick-form").num_columns(2).show(ui, |ui| {
            for (name, value) in values.iter_mut() {
                ui.label(name.as_str());
                ui.text_edit_singleline(value);
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            if ui.button("OK").clicked() {
                actions.extend(state.submit_pick_form());
            }
            if ui.button("Back").clicked()
                && let Some(pick) = state.pick.as_mut()
            {
                pick.form = None;
                pick.error = None;
            }
        });
        return;
    }
    if pick.items.is_empty() {
        ui.label(match pick.kind {
            PickKind::Resources => "The ready MCP servers list no resources.",
            PickKind::Prompts => "The ready MCP servers list no prompts.",
        });
        return;
    }
    let labels: Vec<String> = pick
        .items
        .iter()
        .map(super::attach::PickItem::label)
        .collect();
    let mut chosen = None;
    ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for (i, label) in labels.iter().enumerate() {
            if ui.selectable_label(false, label).clicked() {
                chosen = Some(i);
            }
        }
    });
    if let Some(i) = chosen {
        actions.extend(state.pick_item(i));
    }
}
