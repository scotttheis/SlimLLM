//! Answering a server's sampling request with a local model, after the user approved it.

// Sampling is deprecated from revision 2026-07-28 (SEP-2577) but part of 2025-11-25, which
// SlimLLM speaks; the plan asks for it (task 6.10).
#![allow(deprecated)]

use rmcp::ErrorData;
use rmcp::model::{
    CreateMessageRequestParams, CreateMessageResult, Role, SamplingMessage,
    SamplingMessageContentBlock,
};
use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage, auto_model};
use slimllm_core::engine::RouterClient;

use crate::client::requests::{
    ClientHooks, SamplingAnswer, SamplingRequest, ServerRequest, model_for_hints,
};

fn refuse(why: &str) -> ErrorData {
    ErrorData::invalid_request(why.to_owned(), None)
}

/// Shows the request to the user, then answers with the chosen or hinted local model.
pub(crate) async fn answer_sampling(
    server: &str,
    hooks: &ClientHooks,
    params: CreateMessageRequestParams,
) -> Result<CreateMessageResult, ErrorData> {
    let (Some(requests), Some(settings)) = (&hooks.requests, &hooks.chat) else {
        return Err(refuse(
            "SlimLLM cannot ask the user here, so sampling is refused",
        ));
    };
    let messages: Vec<(String, String)> = params
        .messages
        .iter()
        .map(|message| {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            let text: Vec<String> = message
                .content
                .clone()
                .into_vec()
                .into_iter()
                .map(|block| match block {
                    SamplingMessageContentBlock::Text(text) => text.text,
                    _ => "[non-text content not sent]".to_owned(),
                })
                .collect();
            (role.to_owned(), text.join("\n"))
        })
        .collect();
    let hints: Vec<String> = params
        .model_preferences
        .as_ref()
        .and_then(|p| p.hints.as_ref())
        .into_iter()
        .flatten()
        .filter_map(|h| h.name.clone())
        .collect();
    let request = SamplingRequest {
        system: params.system_prompt.clone(),
        messages: messages.clone(),
        max_tokens: params.max_tokens,
        hints: hints.clone(),
    };
    let (respond, answer) = tokio::sync::oneshot::channel();
    let sent = requests.send(ServerRequest::Sampling {
        server: server.to_owned(),
        request,
        respond,
    });
    let chosen = match (sent, answer.await) {
        (Ok(()), Ok(SamplingAnswer::Approve { model })) => model,
        _ => return Err(refuse("the user declined this sampling request")),
    };
    // A server hint that names a local model wins; then the user's model; then the default.
    let router = RouterClient::new(settings.base_url.clone(), settings.api_key.clone())
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let local: Vec<String> = router
        .models()
        .await
        .map(|models| models.into_iter().map(|m| m.id).collect())
        .unwrap_or_default();
    let model = match model_for_hints(&hints, &local).or(chosen) {
        Some(model) => model,
        None => auto_model(settings)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
    };
    let mut wire: Vec<WireMessage> = params
        .system_prompt
        .iter()
        .map(|s| WireMessage::new("system", s))
        .collect();
    wire.extend(
        messages
            .iter()
            .map(|(role, text)| WireMessage::new(role, text)),
    );
    let mut request = ChatRequest {
        model: Some(model.clone()),
        messages: wire,
        ..ChatRequest::default()
    };
    request
        .params
        .insert("max_tokens".into(), params.max_tokens.into());
    if let Some(temperature) = params.temperature {
        request
            .params
            .insert("temperature".into(), f64::from(temperature).into());
    }
    if let Some(stop) = &params.stop_sequences {
        request
            .params
            .insert("stop".into(), serde_json::json!(stop));
    }
    let client =
        ChatClient::new(settings).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let completion = client
        .complete(&request)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let stop = match completion.finish_reason.as_deref() {
        Some("length") => "maxTokens",
        Some("stop") if !params.stop_sequences.as_ref().is_none_or(Vec::is_empty) => "stopSequence",
        _ => "endTurn",
    };
    let message = SamplingMessage::new(
        Role::Assistant,
        SamplingMessageContentBlock::text(completion.text),
    );
    Ok(CreateMessageResult::new(message, completion.model.unwrap_or(model)).with_stop_reason(stop))
}
