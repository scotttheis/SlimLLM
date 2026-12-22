//! Requests from MCP servers in the TUI (task 6.10): a sampling request is shown in a modal
//! (approve = answer with the chat's model, unless a server hint names a local model); an
//! elicitation request becomes a form (Enter accept, Esc cancel, Ctrl-D decline). One at a
//! time; others wait in a queue.

use std::collections::VecDeque;

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use slimllm_mcp::client::ServerRequest;
use slimllm_mcp::client::requests::{ElicitAnswer, FieldKind, SamplingAnswer, form_values};

use crate::app::{Action, App};
use crate::keys::{self, Command, Context};

/// The request on screen, with the typed values of a form.
#[derive(Debug)]
pub struct ActiveRequest {
    pub request: ServerRequest,
    pub values: Vec<String>,
    pub field: usize,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ServerRequests {
    pub active: Option<ActiveRequest>,
    pub waiting: VecDeque<ServerRequest>,
}

impl ServerRequests {
    pub fn push(&mut self, request: ServerRequest) {
        self.waiting.push_back(request);
        self.next();
    }

    fn next(&mut self) {
        if self.active.is_some() {
            return;
        }
        if let Some(request) = self.waiting.pop_front() {
            let fields = match &request {
                ServerRequest::Elicitation { form, .. } => form.fields.len(),
                ServerRequest::Sampling { .. } => 0,
            };
            self.active = Some(ActiveRequest {
                request,
                values: vec![String::new(); fields],
                field: 0,
                error: None,
            });
        }
    }
}

impl App {
    pub(crate) fn server_request_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        // Both contexts fall back to the "everywhere" bindings, as in every other popup.
        if keys::command(Context::Form, code, ctrl) == Some(Command::StopOrQuit) {
            return self.stop_or_quit();
        }
        let model = self.settings.model.clone();
        let Some(active) = self.server_requests.active.as_mut() else {
            return Action::None;
        };
        let done = match &mut active.request {
            ServerRequest::Sampling { .. } => match keys::command(Context::Approval, code, ctrl) {
                Some(Command::ApproveOnce) => Some(SamplingAnswer::Approve { model }),
                Some(Command::Deny) => Some(SamplingAnswer::Deny),
                _ => None,
            }
            .map(Answer::Sampling),
            ServerRequest::Elicitation { form, .. } => {
                let count = active.values.len().max(1);
                match (keys::command(Context::Form, code, ctrl), code) {
                    (Some(Command::Up), _) => active.field = (active.field + count - 1) % count,
                    (Some(Command::Down), _) => active.field = (active.field + 1) % count,
                    (Some(Command::DeleteBack), _) => {
                        if let Some(value) = active.values.get_mut(active.field) {
                            value.pop();
                        }
                    }
                    (None, KeyCode::Char(c)) if !ctrl => {
                        if let Some(value) = active.values.get_mut(active.field) {
                            value.push(c);
                        }
                    }
                    _ => {}
                }
                match keys::command(Context::Form, code, ctrl) {
                    Some(Command::Save) => match form_values(form, &active.values) {
                        Ok(values) => Some(Answer::Elicit(ElicitAnswer::Accept(values))),
                        Err(error) => {
                            active.error = Some(error);
                            None
                        }
                    },
                    Some(Command::Close) => Some(Answer::Elicit(ElicitAnswer::Cancel)),
                    Some(Command::Deny) => Some(Answer::Elicit(ElicitAnswer::Decline)),
                    _ => None,
                }
            }
        };
        if let Some(answer) = done
            && let Some(active) = self.server_requests.active.take()
        {
            match (active.request, answer) {
                (ServerRequest::Sampling { respond, .. }, Answer::Sampling(answer)) => {
                    let _ = respond.send(answer);
                }
                (ServerRequest::Elicitation { respond, .. }, Answer::Elicit(answer)) => {
                    let _ = respond.send(answer);
                }
                _ => {}
            }
            self.server_requests.next();
        }
        Action::None
    }
}

enum Answer {
    Sampling(SamplingAnswer),
    Elicit(ElicitAnswer),
}

pub fn draw(frame: &mut Frame, app: &App, active: &ActiveRequest, area: Rect) {
    let area = area.inner(Margin::new(4, 2));
    frame.render_widget(Clear, area);
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let (title, lines) = match &active.request {
        ServerRequest::Sampling {
            server, request, ..
        } => {
            let model = app.settings.model.as_deref().unwrap_or("(default)");
            let mut lines = vec![
                Line::styled(
                    format!("MCP server \"{server}\" asks the local model to answer:"),
                    bold,
                ),
                Line::raw(format!(
                    "system prompt: {}",
                    request.system.as_deref().unwrap_or("-")
                )),
            ];
            for (role, text) in &request.messages {
                lines.push(Line::raw(format!("{role}: {text}")));
            }
            lines.push(Line::raw(format!(
                "max tokens {}; model: {model} (a hint matching a local model wins: {})",
                request.max_tokens,
                if request.hints.is_empty() {
                    "-".to_owned()
                } else {
                    request.hints.join(", ")
                }
            )));
            (
                " Sampling request: y/Enter = answer, n/Esc = refuse ",
                lines,
            )
        }
        ServerRequest::Elicitation { server, form, .. } => {
            let mut lines = vec![
                Line::styled(format!("MCP server \"{server}\" asks:"), bold),
                Line::raw(form.message.clone()),
                Line::default(),
            ];
            for (i, field) in form.fields.iter().enumerate() {
                let label = field.title.as_deref().unwrap_or(&field.name);
                let star = if field.required { "*" } else { "" };
                let hint = match &field.kind {
                    FieldKind::Text => String::new(),
                    FieldKind::Number => " (number)".into(),
                    FieldKind::Integer => " (whole number)".into(),
                    FieldKind::Boolean => " (yes/no)".into(),
                    FieldKind::Choice(options) => format!(" ({})", options.join("/")),
                };
                let cursor = if i == active.field { "_" } else { "" };
                let line = Line::raw(format!("{label}{star}{hint}: {}{cursor}", active.values[i]));
                lines.push(if i == active.field {
                    line.style(Style::new().add_modifier(Modifier::REVERSED))
                } else {
                    line
                });
            }
            if let Some(error) = &active.error {
                lines.push(Line::default());
                lines.push(Line::styled(error.clone(), Style::new().fg(Color::Red)));
            }
            (
                " Input requested: Enter = send, Esc = cancel, Ctrl-D = decline ",
                lines,
            )
        }
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(Color::Yellow))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        area,
    );
}

#[cfg(test)]
#[path = "server_requests_tests.rs"]
mod tests;
