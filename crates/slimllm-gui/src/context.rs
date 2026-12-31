//! The context gauge left of the input box and "Compact": how much of the model's context the
//! chat uses (counted by the engine itself), and a button that has the model summarize the
//! chat so a new one can continue from the summary.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use slimllm_core::chat::{ChatRequest, StreamEvent, auto_model};
use slimllm_core::compact::{ASSUMED_CONTEXT, SUMMARY_TOKENS, UNDERSTOOD};

use crate::backend::Backend;
use crate::state::{Action, GuiState, Reply, Role};

/// Used and total tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextUse {
    pub used: u64,
    pub size: u64,
}

impl ContextUse {
    pub fn percent(self) -> u64 {
        (self.used * 100 / self.size.max(1)).min(999)
    }
}

/// What the gauge knows.
#[derive(Debug, Default)]
pub struct ContextGauge {
    /// The last count, for the chat as it was when it was taken.
    pub measured: Option<ContextUse>,
    /// What the last started count was made from; a different stamp means measure again.
    stamp: Option<u64>,
    /// A count is on its way.
    busy: bool,
    /// The engine's latest figure for the answer being written.
    live: Option<u64>,
    /// The model's size has been asked for during this answer.
    asked_live: bool,
    /// Id of the summary being written.
    pub compacting: Option<u64>,
}

impl GuiState {
    /// Changes whenever the gauge's figure is out of date.
    fn context_stamp(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.lines.len().hash(&mut hasher);
        for line in &self.lines {
            (line.text.len(), line.tool_calls.len()).hash(&mut hasher);
            if let Some(block) = &line.tool {
                block.result.as_ref().map(String::len).hash(&mut hasher);
            }
        }
        self.settings.model.hash(&mut hasher);
        self.system_words().hash(&mut hasher);
        (self.switches.md, self.full_access()).hash(&mut hasher);
        (self.model_status.as_deref() == Some("loaded")).hash(&mut hasher);
        hasher.finish()
    }

    /// Why Compact cannot be used now, or `None`.
    pub fn compact_blocked(&self) -> Option<&'static str> {
        if self.streaming.is_some() {
            Some("Wait for the answer to finish.")
        } else if self.context.compacting.is_some() {
            Some("Already compacting.")
        } else if self.model_status.as_deref() != Some("loaded") {
            Some("Load the model first.")
        } else if !self
            .lines
            .iter()
            .any(|l| l.role == Role::Assistant && !l.text.is_empty())
        {
            Some("There is nothing to compact yet.")
        } else {
            None
        }
    }

    /// The Compact button.
    pub fn start_compact(&mut self) -> Option<Action> {
        if self.compact_blocked().is_some() {
            return None;
        }
        let size = self.context.measured.map_or(ASSUMED_CONTEXT, |c| c.size);
        let messages = slimllm_core::compact::request_messages(&self.history(), size);
        self.next_id += 1;
        self.context.compacting = Some(self.next_id);
        let mut params = serde_json::Map::new();
        params.insert("max_tokens".into(), SUMMARY_TOKENS.into());
        Some(Action::Compact {
            id: self.next_id,
            request: ChatRequest {
                model: self.settings.model.clone(),
                messages,
                params,
            },
        })
    }

    /// The summary arrived: it becomes the whole of a new chat (the old one stays saved).
    pub(crate) fn on_compacted(&mut self, id: u64, result: Result<String, String>) {
        if self.context.compacting != Some(id) {
            // Its chat was left meanwhile.
            return;
        }
        self.context.compacting = None;
        match result {
            Ok(summary) if !summary.trim().is_empty() => {
                self.start_shorter_chat();
                self.push(Role::User, slimllm_core::compact::summary_message(&summary));
                self.push(Role::Assistant, UNDERSTOOD);
            }
            Ok(_) => self.push(
                Role::Info,
                "The model returned no summary; nothing was changed.",
            ),
            Err(error) => self.push(Role::Info, format!("Could not compact: {error}")),
        }
    }

    /// A new, empty chat that carries the same conversation on after it was summarized,
    /// with the same buttons on.
    pub(crate) fn start_shorter_chat(&mut self) {
        let system = self.chat.system_prompt.clone();
        let title = self.chat.title.clone();
        let lit = (self.switches.md, self.switches.assistant);
        // The same conversation: an anonymous one goes on as one.
        let anonymous = std::mem::take(&mut self.anonymous);
        self.start_new_chat();
        self.anonymous = anonymous;
        (self.switches.md, self.switches.assistant) = lit;
        self.chat.system_prompt = system;
        self.chat.title = title;
        self.lines.clear();
        self.push(
            Role::Info,
            if anonymous {
                "Context compacted. This chat is still anonymous."
            } else {
                "Context compacted. The full chat is still saved in the Chats list."
            },
        );
        self.dirty = true;
        self.context.measured = None;
    }

    pub(crate) fn on_context(&mut self, result: Result<ContextUse, String>) {
        self.context.busy = false;
        // An error (model not loaded yet) leaves the gauge empty until something changes.
        self.context.measured = result.ok();
        if self.streaming.is_some()
            && let (Some(used), Some(count)) = (self.context.live, self.context.measured.as_mut())
        {
            count.used = used;
        }
    }

    /// The engine said how full the context is, part way through an answer: a long task
    /// with tools is one answer, so the gauge follows its steps.
    pub(crate) fn on_tokens(&mut self, used: u64) {
        self.model_status = Some("loaded".into());
        self.context.live = Some(used);
        if let Some(count) = self.context.measured.as_mut() {
            count.used = used;
        }
    }
}

impl Backend {
    /// Called every frame: counts the chat's tokens when it changed and no answer is running.
    pub fn measure_context(&mut self, state: &mut GuiState) {
        if state.context.busy || state.context.compacting.is_some() {
            return;
        }
        if state.streaming.is_some() {
            // Only if the size is still unknown (the model was loaded by this message).
            if state.context.measured.is_some()
                || state.context.live.is_none()
                || std::mem::replace(&mut state.context.asked_live, true)
            {
                return;
            }
        } else {
            (state.context.live, state.context.asked_live) = (None, false);
            let stamp = state.context_stamp();
            if state.context.stamp == Some(stamp) {
                return;
            }
            state.context.stamp = Some(stamp);
        }
        if state.model_status.as_deref() != Some("loaded") {
            state.context.measured = None;
            return;
        }
        state.context.busy = true;
        let mut text = String::new();
        for message in state.history() {
            text.push_str(&message.role);
            text.push_str(": ");
            text.push_str(&message.content);
            text.push('\n');
            for call in &message.tool_calls {
                text.push_str(&call.function.arguments);
            }
        }
        let (router, settings, tx) = (self.router.clone(), state.settings.clone(), self.tx.clone());
        self.rt.spawn(async move {
            let result = async {
                let model = match settings.model.clone() {
                    Some(model) => model,
                    None => auto_model(&settings).await?,
                };
                let size = router.context_size(&model).await?;
                let used = router.count_tokens(&model, &text).await?;
                Ok::<_, slimllm_core::Error>(ContextUse { used, size })
            }
            .await;
            tx.send(0, Reply::Context(result.map_err(|error| error.to_string())));
        });
    }

    /// Has the model write the summary and reports it as `Reply::Compacted`.
    pub(crate) fn compact(&self, state: &GuiState, id: u64, mut request: ChatRequest) {
        let (client, settings, tx) = (self.client.clone(), state.settings.clone(), self.tx.clone());
        self.rt.spawn(async move {
            let result = async {
                if request.model.is_none() {
                    request.model = Some(auto_model(&settings).await?);
                }
                let mut stream = client.stream(&request).await?;
                let mut summary = String::new();
                while let Some(event) = stream.next().await {
                    if let StreamEvent::Content(piece) = event? {
                        summary.push_str(&piece);
                    }
                }
                Ok::<_, slimllm_core::Error>(summary)
            }
            .await;
            tx.send(id, Reply::Compacted(result.map_err(|e| e.to_string())));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_task_that_summarized_goes_on_as_a_shorter_chat() {
        let mut state = GuiState::new(slimllm_core::client::ClientSettings {
            base_url: "http://127.0.0.1:8080".into(),
            api_key: None,
            model: None,
        });
        state.push(Role::User, "a very long task");
        state.answer_start = state.lines.len();
        state.chat.title = "Long task".into();
        let old = state.chat.id.clone();
        let outcome = slimllm_mcp::toolloop::LoopOutcome {
            compacted: Some(vec![
                slimllm_core::chat::WireMessage::new("user", "summary"),
                slimllm_core::chat::WireMessage::new("assistant", "done"),
            ]),
            ..Default::default()
        };
        state.finish_loop(outcome, Default::default());
        assert_ne!(state.chat.id, old);
        assert_eq!(state.chat.title, "Long task");
        let said: Vec<String> = state.history().into_iter().map(|m| m.content).collect();
        assert_eq!(said, ["summary", "done"]);
    }

    #[test]
    fn the_gauge_follows_the_steps_of_an_answer() {
        let mut state = GuiState::new(slimllm_core::client::ClientSettings {
            base_url: "http://127.0.0.1:8080".into(),
            api_key: None,
            model: None,
        });
        state.streaming = Some(1);
        state.on_context(Ok(ContextUse {
            used: 10,
            size: 1000,
        }));
        state.on_tokens(400);
        assert_eq!(state.context.measured.unwrap().percent(), 40);
        // A count that arrives late does not undo the newer figure.
        state.on_context(Ok(ContextUse {
            used: 10,
            size: 1000,
        }));
        assert_eq!(state.context.measured.unwrap().used, 400);
    }
}
