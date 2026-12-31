//! Sending a chat message, proposing a picture (Draw this), and drawing the picture the
//! chat proposed.

use std::time::{SystemTime, UNIX_EPOCH};

use slimllm_core::chat::{ChatRequest, Finish, ToolCall, ToolFunction, WireMessage};
use slimllm_mcp::picture;
use slimllm_mcp::toolloop::LoopOutcome;

use super::*;
use crate::backend_mcp::answer_with_tools;
use crate::image_state::ImageAction;
use crate::state::DrawThis;

impl Backend {
    /// Starts the answer: through the tool loop when there is any tool to offer.
    pub(crate) fn send_chat(&mut self, state: &GuiState, outgoing: Outgoing) {
        let (client, settings, tx) = (self.client.clone(), state.settings.clone(), self.tx.clone());
        let web = outgoing.internet.then(|| self.web_tools()).flatten();
        // Apps come with the Assistant only.
        let manager = outgoing.assistant.as_ref().and(self.manager.clone());
        let tools = !outgoing.continue_last
            && (web.is_some()
                || outgoing.picture
                || outgoing.avatar.is_some()
                || outgoing.assistant.is_some());
        let task = if tools {
            self.rt.spawn(answer_with_tools(
                client,
                manager,
                web,
                settings,
                outgoing,
                tx,
                self.max_tool_rounds,
                self.router.clone(),
            ))
        } else {
            self.rt.spawn(answer(client, settings, outgoing, tx))
        };
        self.task = Some(task);
    }

    /// Draw this: asks the chat model for a prompt off the window's thread.
    pub(crate) fn draw_this(&mut self, state: &GuiState, ask: DrawThis) {
        let (client, settings, tx) = (self.client.clone(), state.settings.clone(), self.tx.clone());
        self.task = Some(self.rt.spawn(propose(client, settings, ask, tx)));
    }

    /// Yes on a picture proposal: Images gets a new conversation with the prompt, sent.
    pub(crate) fn draw_picture(&mut self, state: &mut GuiState, prompt: String) {
        state.approve_picture();
        self.perform(state, Action::Image(ImageAction::New));
        state.image.input = prompt;
        self.perform(state, Action::Image(ImageAction::Send));
    }
}

/// Sends the proposal back as the tool loop would: the model's `picture__draw` call and its
/// result, so the card is drawn and saved like any other. A model that cannot answer leaves
/// the person's own words as the prompt.
async fn propose(
    client: Arc<ChatClient>,
    settings: ClientSettings,
    ask: DrawThis,
    tx: ReplySender,
) {
    let id = ask.id;
    let mut request = ChatRequest {
        model: ask.model,
        ..ChatRequest::default()
    };
    // On an error the writer below fails too, and falls back.
    if let Ok(Some(model)) =
        model_ops::select_chat_model(&settings, &mut request, ask.keep_model_selection).await
    {
        tx.send(id, Reply::ModelChosen(model));
    }
    let model = request.model.unwrap_or_default();
    let prompt =
        picture::write_prompt_from_chat(&client, &model, &ask.conversation, &ask.request).await;
    // Unique across restarts: a reopened chat finds a result's call by its id.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let call_id = format!("draw-this-{nanos}");
    let mut call = WireMessage::new("assistant", "");
    call.tool_calls = vec![ToolCall {
        id: call_id.clone(),
        kind: "function".into(),
        function: ToolFunction {
            name: picture::TOOL.into(),
            arguments: serde_json::json!({ "prompt": prompt }).to_string(),
        },
    }];
    let mut result = WireMessage::new("tool", picture::RESULT_TEXT);
    result.tool_call_id = Some(call_id);
    let outcome = LoopOutcome {
        messages: vec![call, result],
        finish: Finish::default(),
        compacted: None,
        stopped: None,
        picture: Some(prompt),
    };
    tx.send(id, Reply::LoopDone(outcome, ask.approvals));
}
