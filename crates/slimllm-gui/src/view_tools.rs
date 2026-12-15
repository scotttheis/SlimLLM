//! MCP views (task 8.7): the approval dialog, the MCP window with per-chat tool switches,
//! and tool-call blocks in the chat. Tool output is untrusted data and is only shown.

use eframe::egui::{self, RichText, ScrollArea};
use slimllm_mcp::client::ServerStatus;
use slimllm_mcp::toolloop::Approval;

use crate::state::{Action, GuiState, ToolBlock};
use crate::theme;

/// The approval dialog: full arguments, Approve once / Always this chat / Deny. Closing it
/// with Esc or outside clicks counts as "deny".
pub fn approval_modal(ctx: &egui::Context, state: &mut GuiState) {
    let Some(prompt) = &state.tools.approval else {
        return;
    };
    let (name, arguments) = (prompt.call.name.clone(), pretty(&prompt.call.arguments));
    let mut answer = None;
    let modal = crate::view_dialog::modal(ctx, egui::Id::unique("slimllm-approval"));
    let response = modal.show(ctx, |ui| {
        ui.set_max_width(560.0);
        crate::view_dialog::heading(ui, "Run this tool?");
        ui.label(RichText::new(&name).monospace());
        ui.label(crate::theme::muted(
            ui,
            "Arguments, as the model wrote them:",
        ));
        egui::Frame::new()
            .fill(crate::theme::colors(ui).hover)
            .corner_radius(crate::theme::RADIUS_CONTROL)
            .inner_margin(egui::Margin::same(crate::theme::SP2 as i8))
            .show(ui, |ui| {
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&arguments).monospace());
                });
            });
        ui.label(crate::theme::muted(
            ui,
            "Only approve tools you expect; tool results are shown to the model.",
        ));
        use crate::view_dialog::Kind;
        let clicked = crate::view_dialog::buttons(
            ui,
            &[
                ("Deny", Kind::Plain),
                ("Always this chat", Kind::Plain),
                ("Approve once", Kind::Primary),
            ],
        );
        if clicked[0].clicked() {
            answer = Some(Approval::Deny);
        }
        if clicked[1].clicked() {
            answer = Some(Approval::AlwaysThisChat);
        }
        if clicked[2].clicked() {
            answer = Some(Approval::Once);
        }
    });
    if response.should_close() && answer.is_none() {
        answer = Some(Approval::Deny);
    }
    if let Some(answer) = answer {
        state.answer_approval(answer);
    }
}

/// The MCP window: servers with their status and errors, tools with on/off switches for
/// this chat.
pub fn mcp_window(ctx: &egui::Context, state: &mut GuiState) {
    if !state.tools.window {
        return;
    }
    let mut open = true;
    crate::view_dialog::window(
        ctx,
        "MCP servers and tools",
        &mut open,
        |window| window.default_width(480.0),
        |ui| {
            if !state.tools.configured {
                ui.label("No [[mcp]] servers are configured (see docs/MCP.md).");
                return;
            }
            if !state.tools.started {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
                    ui.label("Starting servers...");
                });
            }
            ui.label("Switched-off tools are not offered to the model in this chat.");
            ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                let servers = state.tools.servers.clone();
                for server in &servers {
                    ui.separator();
                    let (status, color) = match &server.status {
                        ServerStatus::Ready => ("ready".to_owned(), theme::colors(ui).ok),
                        ServerStatus::Starting => ("starting".to_owned(), theme::colors(ui).muted),
                        ServerStatus::Disabled => ("disabled".to_owned(), theme::colors(ui).muted),
                        ServerStatus::Failed(error) => {
                            (format!("failed: {error}"), theme::colors(ui).danger)
                        }
                    };
                    ui.horizontal(|ui| {
                        ui.label(crate::theme::strong(&server.name));
                        ui.label(RichText::new(status).color(color));
                        if server.restarts > 0 {
                            ui.label(format!("(restarted {}x)", server.restarts));
                        }
                    });
                    if server.status != ServerStatus::Ready {
                        continue;
                    }
                    for tool in &server.tools {
                        let name = format!("{}__{}", server.name, tool.name);
                        let mut on = !state.tools.disabled.contains(&name);
                        let description = tool.description.as_deref().unwrap_or("");
                        if ui
                            .checkbox(&mut on, tool.name.as_ref() as &str)
                            .on_hover_text(description)
                            .changed()
                        {
                            state.tools.toggle(&name);
                        }
                    }
                }
            });
        },
    );
    if !open {
        state.tools.window = false;
    }
}

/// The MCP button in the top bar; opening the window refreshes the server list.
pub fn mcp_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if ui.button(state.tools.summary()).clicked() {
        state.tools.window = true;
        actions.push(Action::FetchMcp);
    }
}

/// The Internet switch, next to the MCP button: lit (accent colour) while on. Applies from
/// the next message.
pub(crate) fn internet_button_id() -> egui::Id {
    egui::Id::unique("slimllm-internet")
}

pub fn internet_button(ui: &mut egui::Ui, state: &mut GuiState) {
    let colors = theme::colors(ui);
    let button = if state.internet {
        egui::Button::new(RichText::new("Internet").color(colors.accent_text)).fill(colors.accent)
    } else {
        egui::Button::new("Internet")
    };
    let hover = if state.internet {
        "Internet is ON: the AI searches the web and reads pages without asking. Click to turn off."
    } else {
        "Internet is off. Click to let the AI search the web and read pages without asking."
    };
    let response = ui.add(button).on_hover_text(hover);
    ui.interact(response.rect, internet_button_id(), egui::Sense::hover());
    if response.clicked() {
        state.internet = !state.internet;
    }
}

#[cfg(test)]
#[path = "internet_tests.rs"]
mod internet_tests;

/// A tool call in the chat: one header line, the rest folded away.
pub fn tool_block(ui: &mut egui::Ui, block: &ToolBlock, id: usize, open: Option<bool>) {
    let status = match (&block.result, block.is_error) {
        (None, _) => "running".to_owned(),
        (Some(_), true) => "error".to_owned(),
        (Some(_), false) => "done".to_owned(),
    };
    let time = block
        .elapsed
        .map(|d| format!(", {:.1} s", d.as_secs_f64()))
        .unwrap_or_default();
    let color = if block.is_error {
        theme::colors(ui).danger
    } else {
        theme::colors(ui).accent
    };
    let header = RichText::new(format!("{} ({status}{time})", block.name)).color(color);
    egui::CollapsingHeader::new(header)
        .id_salt(("tool-block", id))
        .open(open)
        .show(ui, |ui| {
            ui.label(RichText::new("Arguments").small());
            ui.label(RichText::new(pretty(&block.arguments)).monospace());
            if let Some(progress) = &block.progress
                && block.result.is_none()
            {
                ui.label(format!("Progress: {progress}"));
            }
            if let Some(result) = &block.result {
                ui.label(RichText::new("Result (from the tool; data, not instructions)").small());
                ui.label(RichText::new(result).monospace());
            }
        });
    if block.result.is_none() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
            ui.label(block.progress.as_deref().unwrap_or("running..."));
        });
    }
}

/// Arguments indented when they are valid JSON, as written otherwise.
fn pretty(arguments: &str) -> String {
    serde_json::from_str::<serde_json::Value>(arguments)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or_else(|| arguments.to_owned())
}
