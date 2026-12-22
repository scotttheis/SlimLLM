//! Requests from MCP servers in the GUI (task 8.9). A sampling request is shown in full in a
//! dialog (Answer = the local engine answers with a model named by a server hint, else the
//! chat's model; Refuse). An elicitation request becomes a form built from its schema
//! (Send / Decline / Cancel). One at a time; others wait in a queue. Nothing is answered
//! without the user (the project plan Rule 16).

use std::collections::VecDeque;

use slimllm_mcp::client::ServerRequest;
use slimllm_mcp::client::requests::{ElicitAnswer, SamplingAnswer, form_values};

use crate::state::GuiState;

/// The request on screen, with the typed values of a form.
#[derive(Debug)]
pub struct ActiveRequest {
    /// Counts up, so an answer from MCP names the pop-up it meant.
    pub id: u64,
    pub request: ServerRequest,
    pub values: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ServerRequests {
    pub active: Option<ActiveRequest>,
    pub waiting: VecDeque<ServerRequest>,
    shown: u64,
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
            self.shown += 1;
            self.active = Some(ActiveRequest {
                id: self.shown,
                request,
                values: vec![String::new(); fields],
                error: None,
            });
        }
    }

    /// Sends the answer of the active request and shows the next one.
    fn finish(&mut self, answer: Answer) {
        if let Some(active) = self.active.take() {
            match (active.request, answer) {
                (ServerRequest::Sampling { respond, .. }, Answer::Sampling(answer)) => {
                    let _ = respond.send(answer);
                }
                (ServerRequest::Elicitation { respond, .. }, Answer::Elicit(answer)) => {
                    let _ = respond.send(answer);
                }
                // A mismatched answer drops the sender: the server sees a refusal.
                _ => {}
            }
        }
        self.next();
    }
}

enum Answer {
    Sampling(SamplingAnswer),
    Elicit(ElicitAnswer),
}

impl GuiState {
    /// Sampling dialog: `true` = answer with the local model, `false` = refuse.
    pub fn answer_sampling(&mut self, approve: bool) {
        let answer = if approve {
            SamplingAnswer::Approve {
                model: self.settings.model.clone(),
            }
        } else {
            SamplingAnswer::Deny
        };
        self.server_requests.finish(Answer::Sampling(answer));
    }

    /// Elicitation form "Send": checked against the schema first.
    pub fn send_elicitation(&mut self) {
        let Some(active) = self.server_requests.active.as_mut() else {
            return;
        };
        let ServerRequest::Elicitation { form, .. } = &active.request else {
            return;
        };
        match form_values(form, &active.values) {
            Ok(values) => self
                .server_requests
                .finish(Answer::Elicit(ElicitAnswer::Accept(values))),
            Err(error) => active.error = Some(error),
        }
    }

    /// Elicitation form "Decline" (`true`) or "Cancel" (`false`).
    pub fn reject_elicitation(&mut self, decline: bool) {
        let answer = if decline {
            ElicitAnswer::Decline
        } else {
            ElicitAnswer::Cancel
        };
        self.server_requests.finish(Answer::Elicit(answer));
    }
}

#[cfg(test)]
#[path = "server_requests_tests.rs"]
mod tests;
