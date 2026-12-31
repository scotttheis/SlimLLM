//! MCP tools for sending, editing and redoing turns in saved chats.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::chat::{ChatClient, ChatRequest, StreamEvent, auto_model};
use slimllm_core::chats::{Chat, ChatMessage, ChatStore, JsonChatStore};
use slimllm_core::compact::{
    ASSUMED_CONTEXT, SUMMARY_TOKENS, UNDERSTOOD, request_messages, summary_message,
};

use crate::server::SlimServer;

fn data(value: impl serde::Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

fn failure(error: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SavedChatPromptParams {
    /// Saved chat id.
    pub id: String,
    /// User message to append to the saved conversation.
    pub prompt: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SavedChatParams {
    /// Saved chat id.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditChatMessageParams {
    /// Saved chat id.
    pub id: String,
    /// Zero-based index in the saved chat's `messages` array.
    pub index: usize,
    /// The new message text.
    pub content: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemoveChatTurnParams {
    /// Saved chat id.
    pub id: String,
    /// Zero-based index of a user or assistant message. Removing a user message removes its whole turn.
    pub index: usize,
}

#[tool_router(router = saved_chat_actions_router, vis = "pub")]
impl SlimServer {
    #[tool(
        description = "Compact a long saved chat, like the Compact button: the local model sums it up and a new saved chat starts from that summary. The old chat stays as it was. Ask the user to approve running the model and adding a chat first.",
        annotations(
            title = "Compact saved chat",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn compact_saved_chat(
        &self,
        Parameters(params): Parameters<SavedChatParams>,
    ) -> CallToolResult {
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let old = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        if !old
            .messages
            .iter()
            .any(|m| m.role == "assistant" && !m.content.is_empty())
        {
            return failure("there is nothing to compact yet");
        }
        if let Err(error) = self.free_gpu_for_chat().await {
            return failure(error);
        }
        let model = match old.model.clone().or_else(|| self.ctx.client.model.clone()) {
            Some(model) => model,
            None => match auto_model(&self.ctx.client).await {
                Ok(model) => model,
                Err(error) => return failure(error),
            },
        };
        let history: Vec<_> = old.messages.iter().map(ChatMessage::to_wire).collect();
        let mut limit = serde_json::Map::new();
        limit.insert("max_tokens".into(), SUMMARY_TOKENS.into());
        let request = ChatRequest {
            model: Some(model.clone()),
            messages: request_messages(&history, ASSUMED_CONTEXT),
            params: limit,
        };
        let answer = async { ChatClient::new(&self.ctx.client)?.complete(&request).await };
        let summary = match answer.await {
            Ok(answer) => answer.text,
            Err(error) => return failure(error),
        };
        if summary.trim().is_empty() {
            return failure("the model returned no summary; nothing was changed");
        }
        let mut chat = Chat::new();
        chat.title = format!("{} (compacted)", old.title);
        chat.model = Some(model);
        chat.system_prompt = old.system_prompt;
        chat.messages = vec![
            ChatMessage::new("user", summary_message(&summary)),
            ChatMessage::new("assistant", UNDERSTOOD),
        ];
        match store.save(&mut chat) {
            Ok(()) => data(json!({
                "id": chat.id,
                "compacted_from": old.id,
                "summary": summary.trim(),
            })),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Append a user message to a saved chat, generate a local-model answer, and save both messages. Ask the user to approve writing to the saved chat and running the model first. The MCP request can be cancelled to stop generation; the partial turn remains saved.",
        annotations(
            title = "Send saved chat message",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn send_saved_chat(
        &self,
        Parameters(params): Parameters<SavedChatPromptParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        if params.prompt.trim().is_empty() {
            return failure("prompt must not be blank");
        }
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let mut chat = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        chat.messages.push(ChatMessage::new("user", params.prompt));
        self.generate_saved_reply(&store, &mut chat, &context, false)
            .await
    }

    #[tool(
        description = "Redo the most recent saved-chat answer by discarding that turn's answer and asking the model again. Ask the user to approve changing the saved chat and running the model first. The MCP request can be cancelled; the question and partial answer remain saved.",
        annotations(
            title = "Redo saved chat answer",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn redo_saved_chat(
        &self,
        Parameters(params): Parameters<SavedChatParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let mut chat = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        let Some(last_user) = chat
            .messages
            .iter()
            .rposition(|message| message.role == "user")
        else {
            return failure("saved chat has no user message to redo");
        };
        chat.messages.truncate(last_user + 1);
        self.generate_saved_reply(&store, &mut chat, &context, false)
            .await
    }

    #[tool(
        description = "Carry on a saved chat, like the Continue button. When it ends with an answer, the model writes on from the end of that answer, including text changed by edit_saved_chat_message. When it ends with an unanswered question or tool results, the model answers that. To say something new, use send_saved_chat. Ask the user to approve changing the saved chat and running the model first.",
        annotations(
            title = "Continue saved chat answer",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn continue_saved_chat(
        &self,
        Parameters(params): Parameters<SavedChatParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let mut chat = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        // An answer that was stopped before its first word is asked for again.
        while chat.messages.last().is_some_and(|message| {
            message.role == "assistant"
                && message.content.is_empty()
                && message.tool_calls.is_empty()
        }) {
            chat.messages.pop();
        }
        if !chat.messages.iter().any(|message| message.role == "user") {
            return failure("nothing to continue yet: the saved chat has no user message");
        }
        let Some(last) = chat.messages.last() else {
            return failure("nothing to continue yet: the saved chat is empty");
        };
        if !last.tool_calls.is_empty() {
            return failure("the saved chat ends with a tool call that has no result");
        }
        let write_on = last.role == "assistant";
        self.generate_saved_reply(&store, &mut chat, &context, write_on)
            .await
    }

    #[tool(
        description = "Edit the text of one saved user or assistant message. Assistant messages that contain tool calls cannot be edited. Ask the user to approve changing the saved chat first.",
        annotations(
            title = "Edit saved chat message",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn edit_saved_chat_message(
        &self,
        Parameters(params): Parameters<EditChatMessageParams>,
    ) -> CallToolResult {
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let mut chat = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        let Some(message) = chat.messages.get_mut(params.index) else {
            return failure(format!("message index {} is out of range", params.index));
        };
        if !matches!(message.role.as_str(), "user" | "assistant") {
            return failure("only user and assistant messages can be edited");
        }
        if !message.tool_calls.is_empty() {
            return failure("assistant messages with tool calls cannot be edited");
        }
        message.content = params.content;
        match store.save(&mut chat) {
            Ok(()) => data(json!({"id": chat.id, "index": params.index, "saved": true})),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Remove one saved chat turn or answer. Select a user message to remove the full turn, or an assistant message to remove that answer and its later tool results while keeping the question. Ask the user to approve changing the saved chat first.",
        annotations(
            title = "Remove saved chat turn",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn remove_saved_chat_turn(
        &self,
        Parameters(params): Parameters<RemoveChatTurnParams>,
    ) -> CallToolResult {
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let mut chat = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        let Some(selected) = chat.messages.get(params.index) else {
            return failure(format!("message index {} is out of range", params.index));
        };
        if !matches!(selected.role.as_str(), "user" | "assistant") {
            return failure("only user or assistant messages can select a turn to remove");
        }
        if selected.role == "assistant"
            && !chat.messages[..params.index]
                .iter()
                .any(|message| message.role == "user")
        {
            return failure("assistant message does not belong to a user turn");
        }
        let end = chat.messages[params.index + 1..]
            .iter()
            .position(|message| message.role == "user")
            .map_or(chat.messages.len(), |offset| params.index + 1 + offset);
        chat.messages.drain(params.index..end);
        match store.save(&mut chat) {
            Ok(()) => data(json!({"id": chat.id, "removed": true})),
            Err(error) => failure(error),
        }
    }
}

impl SlimServer {
    async fn generate_saved_reply(
        &self,
        store: &JsonChatStore,
        chat: &mut Chat,
        context: &RequestContext<RoleServer>,
        continue_last: bool,
    ) -> CallToolResult {
        // Before the chat is saved, so a refusal leaves it as it was.
        if let Err(error) = self.free_gpu_for_chat().await {
            return failure(error);
        }
        let model = match chat.model.clone().or_else(|| self.ctx.client.model.clone()) {
            Some(model) => model,
            None => match auto_model(&self.ctx.client).await {
                Ok(model) => model,
                Err(error) => return failure(error),
            },
        };
        chat.model = Some(model.clone());
        let mut messages = Vec::with_capacity(chat.messages.len() + 1);
        if let Some(system) = chat
            .system_prompt
            .as_deref()
            .filter(|prompt| !prompt.trim().is_empty())
        {
            messages.push(slimllm_core::chat::WireMessage::new("system", system));
        }
        messages.extend(chat.messages.iter().map(ChatMessage::to_wire));
        if !continue_last {
            chat.messages.push(ChatMessage::new("assistant", ""));
        }
        let answer_index = chat.messages.len() - 1;
        if let Err(error) = store.save(chat) {
            return failure(error);
        }
        let mut request = ChatRequest {
            model: Some(model.clone()),
            messages,
            params: serde_json::Map::new(),
        };
        if continue_last {
            request.prefill_answer();
        }
        let client = match ChatClient::new(&self.ctx.client) {
            Ok(client) => client,
            Err(error) => return failure(error),
        };
        let mut stream = match client.stream(&request).await {
            Ok(stream) => stream,
            Err(error) => return failure(error),
        };
        let result = loop {
            tokio::select! {
                () = context.ct.cancelled() => break Err("cancelled".to_owned()),
                event = stream.next() => match event {
                    Some(Ok(StreamEvent::Content(text))) => chat.messages[answer_index].content.push_str(&text),
                    Some(Ok(StreamEvent::Done(_))) | None => break Ok(()),
                    Some(Ok(StreamEvent::ToolCallDelta { .. } | StreamEvent::Tokens(_))) => {},
                    Some(Err(error)) => break Err(error.to_string()),
                }
            }
        };
        drop(stream);
        if let Err(error) = store.save(chat) {
            return failure(error);
        }
        match result {
            Ok(()) => data(json!({
                "id": chat.id,
                "model": model,
                "answer": chat.messages[answer_index].content,
                "saved": true
            })),
            Err(error) => failure(format!(
                "{error}; the question and any partial answer remain saved"
            )),
        }
    }
}
