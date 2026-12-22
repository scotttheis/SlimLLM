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
        self.chat.system_prompt.hash(&mut hasher);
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
    pub(crate) fn on_compacted(&mut self, result: Result<String, String>) {
        self.context.compacting = None;
        match result {
            Ok(summary) if !summary.trim().is_empty() => {
                let system = self.chat.system_prompt.clone();
                self.start_new_chat();
                self.chat.system_prompt = system;
                self.lines.clear();
                self.push(
                    Role::Info,
                    "Context compacted. The full chat is still saved in the Chats list.",
                );
                self.push(Role::User, slimllm_core::compact::summary_message(&summary));
                self.push(Role::Assistant, UNDERSTOOD);
                self.dirty = true;
                self.context.measured = None;
            }
            Ok(_) => self.push(
                Role::Info,
                "The model returned no summary; nothing was changed.",
            ),
            Err(error) => self.push(Role::Info, format!("Could not compact: {error}")),
        }
    }

    pub(crate) fn on_context(&mut self, result: Result<ContextUse, String>) {
        self.context.busy = false;
        // An error (model not loaded yet) leaves the gauge empty until something changes.
        self.context.measured = result.ok();
    }
}

impl Backend {
    /// Called every frame: counts the chat's tokens when it changed and no answer is running.
    pub fn measure_context(&mut self, state: &mut GuiState) {
        if state.context.busy || state.streaming.is_some() || state.context.compacting.is_some() {
            return;
        }
        let stamp = state.context_stamp();
        if state.context.stamp == Some(stamp) {
            return;
        }
        state.context.stamp = Some(stamp);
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
