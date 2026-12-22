//! Dialogs for requests from MCP servers (task 8.9): sampling (shown in full; Answer or
//! Refuse) and elicitation (a form from the server's schema; Send, Decline or Cancel).
//! Esc counts as Refuse / Cancel.

use eframe::egui::{self, ComboBox, RichText, ScrollArea};
use slimllm_mcp::client::ServerRequest;
use slimllm_mcp::client::requests::FieldKind;

use crate::state::GuiState;
use crate::theme;

enum Choice {
    Sample(bool),
    Send,
    Reject(bool),
}

pub fn request_modal(ctx: &egui::Context, state: &mut GuiState) {
    let model = state
        .settings
        .model
        .clone()
        .unwrap_or_else(|| "(default)".into());
    let Some(active) = state.server_requests.active.as_mut() else {
        return;
    };
    let mut choice = None;
    let is_sampling = matches!(active.request, ServerRequest::Sampling { .. });
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("slimllm-server-request"));
    let response = modal.show(ctx, |ui| {
        ui.set_max_width(600.0);
        match &active.request {
            ServerRequest::Sampling {
                server, request, ..
            } => {
                crate::view_dialog::heading(ui, "Sampling request");
                ui.label(format!("MCP server \"{server}\" asks the local model to answer:"));
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    ui.label(format!(
                        "Personality: {}",
                        request.system.as_deref().unwrap_or("-")
                    ));
                    for (role, text) in &request.messages {
                        ui.label(RichText::new(format!("{role}: {text}")).monospace());
                    }
                });
                let hints = if request.hints.is_empty() {
                    "-".to_owned()
                } else {
                    request.hints.join(", ")
                };
                ui.label(format!(
                    "Max tokens {}; model {model} (a server hint matching a local model wins: {hints}).",
                    request.max_tokens
                ));
                use crate::view_dialog::Kind;
                let clicked = crate::view_dialog::buttons(
                    ui,
                    &[("Refuse", Kind::Plain), ("Answer", Kind::Primary)],
                );
                if clicked[1].clicked() {
                    choice = Some(Choice::Sample(true));
                }
                if clicked[0].clicked() {
                    choice = Some(Choice::Sample(false));
                }
            }
            ServerRequest::Elicitation { server, form, .. } => {
                crate::view_dialog::heading(ui, "Input requested");
                ui.label(format!("MCP server \"{server}\" asks:"));
                ui.label(crate::theme::strong(&form.message));
                egui::Grid::new("elicit-form").num_columns(2).show(ui, |ui| {
                    for (i, field) in form.fields.iter().enumerate() {
                        let label = field.title.as_deref().unwrap_or(&field.name);
                        let star = if field.required { " *" } else { "" };
                        ui.label(format!("{label}{star}"));
                        let value = &mut active.values[i];
                        match &field.kind {
                            FieldKind::Choice(options) => {
                                ComboBox::from_id_salt(("elicit-choice", i))
                                    .selected_text(value.as_str())
                                    .show_ui(ui, |ui| {
                                        for option in options {
                                            ui.selectable_value(value, option.clone(), option);
                                        }
                                    });
                            }
                            kind => {
                                let hint = match kind {
                                    FieldKind::Number => "number",
                                    FieldKind::Integer => "whole number",
                                    FieldKind::Boolean => "yes or no",
                                    _ => "",
                                };
                                ui.add(egui::TextEdit::singleline(value).hint_text(hint));
                            }
                        }
                        ui.end_row();
                    }
                });
                if let Some(error) = &active.error {
                    ui.label(RichText::new(error).color(theme::colors(ui).danger));
                }
                use crate::view_dialog::Kind;
                let clicked = crate::view_dialog::buttons(
                    ui,
                    &[
                        ("Cancel", Kind::Plain),
                        ("Decline", Kind::Plain),
                        ("Send", Kind::Primary),
                    ],
                );
                if clicked[2].clicked() {
                    choice = Some(Choice::Send);
                }
                if clicked[1].clicked() {
                    choice = Some(Choice::Reject(true));
                }
                if clicked[0].clicked() {
                    choice = Some(Choice::Reject(false));
                }
            }
        }
    });
    if response.should_close() && choice.is_none() {
        choice = Some(if is_sampling {
            Choice::Sample(false)
        } else {
            Choice::Reject(false)
        });
    }
    match choice {
        Some(Choice::Sample(approve)) => state.answer_sampling(approve),
        Some(Choice::Send) => state.send_elicitation(),
        Some(Choice::Reject(decline)) => state.reject_elicitation(decline),
        None => {}
    }
}
