//! The tool-call loop (task 6.7), independent of any front end: offer MCP tools to the
//! model, collect its streamed tool calls (shapes from task 6.1), ask an `Approver`, run the
//! calls, send the results back, and repeat until the model answers with text or
//! `max_tool_rounds` is reached. Tool results are untrusted data for the model; nothing in
//! them is executed by SlimLLM.
//!
//! Cancelling = dropping the future: the HTTP stream closes (llama-server stops) and a
//! running MCP call is dropped, which makes rmcp send `notifications/cancelled`. A TUI
//! interjection drops only the current model stream; an action already running can finish.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use rmcp::model::{CallToolResult, ContentBlock, JsonObject, Tool};
use serde_json::{Value, json};
use slimllm_core::chat::{
    ChatClient, ChatRequest, Finish, StreamEvent, ToolCall, ToolFunction, WireMessage,
};
use slimllm_core::engine::RouterClient;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::apps;
use crate::client::McpManager;
use crate::computer::ComputerTools;
use crate::context_fit;
use crate::picture;
use crate::web::{self, WebTools};

#[path = "toolloop_wire.rs"]
mod wire;
use wire::{
    TOO_LONG, measure, nearly_full, parse_arguments, stream_turn, stream_turn_interruptible,
    without_system,
};
pub use wire::{openai_tools, result_text};

#[path = "toolloop_call.rs"]
mod call;

/// What the model hears when it asks for a search after search was withdrawn this turn.
fn search_withdrawn() -> String {
    format!(
        "{}; search is off for the rest of this answer. Do not search again: answer with \
         what you have, or read a site you already know with {}.",
        web::SEARCH_DOWN,
        web::FETCH
    )
}

/// Default `max_tool_rounds`.
pub const DEFAULT_MAX_TOOL_ROUNDS: usize = 8;
/// Rounds that only look up apps and tools are free up to this many in one answer.
const FREE_LOOKUP_ROUNDS: usize = 12;

const INTERNET_INSTRUCTIONS: &str = concat!(
    "Internet is enabled for this chat. For current or changing facts, including weather, ",
    "you must call internet__search before answering. Use internet__fetch to read relevant ",
    "results when snippets are not enough, and cite pages with Markdown links. Never say ",
    "internet is unavailable without trying the tools. If a tool reports an error or no ",
    "results, explain that accurately and do not imply you verified the answer."
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approval {
    Once,
    AlwaysThisChat,
    Deny,
}

/// A tool call the model asked for.
#[derive(Clone, Debug)]
pub struct PendingCall {
    pub id: String,
    /// `<server>__<tool>`, as the model named it.
    pub name: String,
    /// The arguments exactly as the model wrote them (JSON text).
    pub arguments: String,
}

/// Asks the user whether a call may run. Front ends show the full arguments.
pub trait Approver: Send {
    fn approve(&mut self, call: &PendingCall) -> impl Future<Output = Approval> + Send;
}

/// "Always this chat" answers, kept by the front end for the whole chat.
#[derive(Clone, Debug, Default)]
pub struct ChatApprovals {
    always: HashSet<String>,
}

#[derive(Clone, Debug)]
pub enum LoopEvent {
    /// Answer text as it streams.
    Content(String),
    /// A user added information; `merged` means no answer text existed yet.
    Interjected { text: String, merged: bool },
    /// Something SlimLLM did that the user should know (not part of the conversation).
    Notice(String),
    /// Tokens now in the model's context, counted by the engine.
    Tokens(u64),
    /// A call was approved (or auto-approved) and is running.
    CallStarted(PendingCall),
    /// A call ended (or was denied, or could not run); `text` is what the model receives.
    CallFinished {
        call: PendingCall,
        text: String,
        is_error: bool,
        elapsed: Duration,
    },
}

#[derive(Clone, Debug, Default)]
pub struct LoopOutcome {
    /// Messages after the caller's original user message, in order: answer fragments, added
    /// user messages, assistant tool-call turns, tool results, and the final answer (if any).
    pub messages: Vec<WireMessage>,
    pub finish: Finish,
    /// Set when the context was compacted: the whole conversation (without the system
    /// prompt) that replaces the caller's copy, `messages` included.
    pub compacted: Option<Vec<WireMessage>>,
    /// Why the loop stopped before the model answered with text, if it did.
    pub stopped: Option<String>,
    /// The prompt of a picture the model proposed; the turn ended there.
    pub picture: Option<String>,
}

pub struct ToolLoop<'a> {
    pub client: &'a ChatClient,
    pub manager: &'a McpManager,
    pub max_tool_rounds: usize,
    /// Tools switched on for this chat (by namespaced name); `None` = all.
    pub enabled: Option<&'a HashSet<String>>,
    /// Tools switched off for this chat. With apps started on demand the tool names are not
    /// known up front, so this is how a switched-off tool stays off.
    pub disabled: Option<&'a HashSet<String>>,
    /// The built-in internet tools, when the user switched the internet on. They are
    /// offered next to the MCP tools and run without asking (the user's choice).
    pub web: Option<&'a WebTools>,
    /// Full access to this computer (files and commands), only in the full-access CLI.
    /// These run without asking (the user's choice).
    pub computer: Option<&'a ComputerTools>,
    /// Offer the built-in picture tool (`picture__draw`). A call ends the turn.
    pub picture: bool,
    /// The model's context: when it is nearly full, the older work is summarized and
    /// the loop carries on. `None` = send everything.
    pub window: Option<Window>,
}

/// How big the model's context is and how full it was after the last answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub size: u64,
    pub used: Option<u64>,
}

/// The engine's latest token count and how many messages it covers.
#[derive(Clone, Copy)]
struct Counted {
    tokens: u64,
    messages: usize,
}

async fn stream_turn_maybe(
    client: &ChatClient,
    request: &ChatRequest,
    events: &mut (impl FnMut(LoopEvent) + Send),
    interjections: Option<&mut UnboundedReceiver<String>>,
) -> slimllm_core::Result<(String, Vec<ToolCall>, Finish, Option<String>)> {
    match interjections {
        Some(receiver) => stream_turn_interruptible(client, request, events, receiver).await,
        None => {
            let (text, calls, finish) = stream_turn(client, request, events).await?;
            Ok((text, calls, finish, None))
        }
    }
}

fn append_interjection(
    request: &mut ChatRequest,
    outcome: &mut LoopOutcome,
    turn_start: usize,
    partial_answer: &str,
    text: String,
    events: &mut (impl FnMut(LoopEvent) + Send),
) {
    let previous_len = request.messages.len();
    let merged = request.append_interjection(partial_answer, &text);
    if merged {
        if let Some(index) = previous_len.checked_sub(1)
            && index >= turn_start
            && let (Some(outcome_message), Some(request_message)) = (
                outcome.messages.get_mut(index - turn_start),
                request.messages.get(index),
            )
        {
            outcome_message.content.clone_from(&request_message.content);
        }
    } else {
        outcome
            .messages
            .extend_from_slice(&request.messages[previous_len..]);
    }
    events(LoopEvent::Interjected { text, merged });
}

fn drain_interjections(
    receiver: &mut UnboundedReceiver<String>,
    request: &mut ChatRequest,
    outcome: &mut LoopOutcome,
    turn_start: usize,
    events: &mut (impl FnMut(LoopEvent) + Send),
) -> bool {
    let mut received = false;
    while let Ok(text) = receiver.try_recv() {
        append_interjection(request, outcome, turn_start, "", text, events);
        received = true;
    }
    received
}

impl ToolLoop<'_> {
    /// Runs one user turn. `request.messages` is the conversation so far.
    pub async fn run(
        &self,
        request: ChatRequest,
        approvals: &mut ChatApprovals,
        approver: &mut impl Approver,
        events: &mut (impl FnMut(LoopEvent) + Send),
    ) -> slimllm_core::Result<LoopOutcome> {
        self.run_measuring(None, request, approvals, approver, events)
            .await
    }

    /// Like [`Self::run`]. While `window` is unknown (the model was not loaded yet when the
    /// message was sent), its size is read from `router` once the engine has the model.
    pub async fn run_measuring(
        &self,
        router: Option<&RouterClient>,
        request: ChatRequest,
        approvals: &mut ChatApprovals,
        approver: &mut impl Approver,
        events: &mut (impl FnMut(LoopEvent) + Send),
    ) -> slimllm_core::Result<LoopOutcome> {
        self.run_measuring_inner(router, request, approvals, approver, events, None)
            .await
    }

    /// Like [`Self::run_measuring`], but lets the caller add messages while the model replies.
    pub async fn run_measuring_with_interjections(
        &self,
        router: Option<&RouterClient>,
        request: ChatRequest,
        approvals: &mut ChatApprovals,
        approver: &mut impl Approver,
        events: &mut (impl FnMut(LoopEvent) + Send),
        interjections: &mut UnboundedReceiver<String>,
    ) -> slimllm_core::Result<LoopOutcome> {
        self.run_measuring_inner(
            router,
            request,
            approvals,
            approver,
            events,
            Some(interjections),
        )
        .await
    }

    async fn run_measuring_inner(
        &self,
        router: Option<&RouterClient>,
        mut request: ChatRequest,
        approvals: &mut ChatApprovals,
        approver: &mut impl Approver,
        events: &mut (impl FnMut(LoopEvent) + Send),
        mut interjections: Option<&mut UnboundedReceiver<String>>,
    ) -> slimllm_core::Result<LoopOutcome> {
        let mut window = self.window;
        if self.web.is_some() {
            add_internet_instructions(&mut request);
        }
        let mut tools: Vec<(String, Tool)> = if self.manager.is_lazy() {
            apps::tools(&self.manager.app_names())
        } else {
            self.manager
                .tools()
                .await
                .into_iter()
                .filter(|(name, _)| self.enabled.is_none_or(|on| on.contains(name)))
                .filter(|(name, _)| !self.switched_off(name))
                .filter(|(name, _)| self.web.is_none() || !WebTools::handles(name))
                .collect()
        };
        if self.web.is_some() {
            tools.extend(WebTools::tools());
        }
        if self.computer.is_some() {
            tools.retain(|(name, _)| !ComputerTools::handles(name));
            tools.extend(ComputerTools::tools());
        }
        if self.picture {
            tools.retain(|(name, _)| name != picture::TOOL);
            tools.push(picture::tool());
        }
        if !tools.is_empty() {
            request.params.insert("tools".into(), openai_tools(&tools));
            request
                .params
                .insert("parallel_tool_calls".into(), Value::Bool(true));
        }
        let mut outcome = LoopOutcome::default();
        let turn_start = request.messages.len();
        let mut malformed = 0;
        // Once every search engine in the chain failed, search is withdrawn for the rest of
        // this turn: the model stops retrying it (which only used up the rounds) and SlimLLM
        // sends no more searches until the next message.
        let mut search_off = false;
        // Before the first round, the caller's figure covers all but the new question.
        let mut counted = self.window.and_then(|w| w.used).map(|tokens| Counted {
            tokens,
            messages: request.messages.len().saturating_sub(1),
        });
        let mut compacted = false;
        let mut tool_rounds = 0;
        let mut lookup_rounds = 0;
        'rounds: loop {
            if let Some(receiver) = interjections.as_deref_mut()
                && drain_interjections(receiver, &mut request, &mut outcome, turn_start, events)
            {
                counted = None;
            }
            // The first answer has loaded the model, so its size can be asked for now.
            if window.is_none() && tool_rounds > 0 {
                window = measure(router, &request).await;
            }
            if nearly_full(window, &request, counted)
                && self.compact(window, &mut request, events).await
            {
                compacted = true;
            }
            let mut tokens = None;
            let mut watch = |event: LoopEvent| {
                if let LoopEvent::Tokens(n) = event {
                    tokens = Some(n);
                }
                events(event);
            };
            let mut turned = stream_turn_maybe(
                self.client,
                &request,
                &mut watch,
                interjections.as_deref_mut(),
            )
            .await;
            // The count was too low after all: compact and ask once more.
            if let Err(error) = &turned
                && error.to_string().contains(TOO_LONG)
            {
                if window.is_none() {
                    window = measure(router, &request).await;
                }
                if self.compact(window, &mut request, events).await {
                    compacted = true;
                    turned = stream_turn_maybe(
                        self.client,
                        &request,
                        events,
                        interjections.as_deref_mut(),
                    )
                    .await;
                }
            }
            let (text, calls, finish, interjected) = turned?;
            if let Some(message) = interjected {
                append_interjection(
                    &mut request,
                    &mut outcome,
                    turn_start,
                    &text,
                    message,
                    events,
                );
                counted = None;
                continue;
            }
            outcome.finish = finish;
            if calls.is_empty() {
                let answer = WireMessage::new("assistant", text);
                outcome.messages.push(answer.clone());
                request.messages.push(answer);
                if let Some(receiver) = interjections.as_deref_mut()
                    && drain_interjections(receiver, &mut request, &mut outcome, turn_start, events)
                {
                    counted = None;
                    continue;
                }
                outcome.compacted = compacted.then(|| without_system(&request.messages));
                return Ok(outcome);
            }
            if let Some((chosen, prompt)) = self.proposed_picture(&calls) {
                let mut turn = WireMessage::new("assistant", text);
                turn.tool_calls = calls.clone();
                request.messages.push(turn.clone());
                outcome.messages.push(turn);
                for result in call::picture_results(&calls, chosen, events) {
                    request.messages.push(result.clone());
                    outcome.messages.push(result);
                }
                if let Some(receiver) = interjections.as_deref_mut()
                    && drain_interjections(receiver, &mut request, &mut outcome, turn_start, events)
                {
                    outcome.picture = None;
                    counted = None;
                    continue;
                }
                outcome.picture = Some(prompt);
                outcome.compacted = compacted.then(|| without_system(&request.messages));
                return Ok(outcome);
            }
            if tool_rounds == self.max_tool_rounds {
                let answer = WireMessage::new("assistant", text);
                request.messages.push(answer.clone());
                outcome.compacted = compacted.then(|| without_system(&request.messages));
                outcome.messages.push(answer);
                outcome.stopped = Some(format!(
                    "stopped after {} tool rounds (max_tool_rounds); the model kept calling tools",
                    self.max_tool_rounds
                ));
                return Ok(outcome);
            }
            let mut turn = WireMessage::new("assistant", text);
            turn.tool_calls = calls.clone();
            request.messages.push(turn.clone());
            outcome.messages.push(turn);
            counted = tokens.map(|tokens| Counted {
                tokens,
                messages: request.messages.len(),
            });
            let mut started_any = false;
            for (i, call) in calls.iter().enumerate() {
                let mut queued = Vec::new();
                if let Some(receiver) = interjections.as_deref_mut() {
                    while let Ok(message) = receiver.try_recv() {
                        queued.push(message);
                    }
                }
                if !queued.is_empty() {
                    for skipped in &calls[i..] {
                        let pending = PendingCall {
                            id: skipped.id.clone(),
                            name: skipped.function.name.clone(),
                            arguments: skipped.function.arguments.clone(),
                        };
                        let text = "Not run because you added a message before the action started.";
                        events(LoopEvent::CallStarted(pending.clone()));
                        events(LoopEvent::CallFinished {
                            call: pending,
                            text: text.into(),
                            is_error: false,
                            elapsed: Duration::ZERO,
                        });
                        let mut result = WireMessage::new("tool", text);
                        result.tool_call_id = Some(skipped.id.clone());
                        request.messages.push(result.clone());
                        outcome.messages.push(result);
                    }
                    for message in queued {
                        append_interjection(
                            &mut request,
                            &mut outcome,
                            turn_start,
                            "",
                            message,
                            events,
                        );
                    }
                    counted = None;
                    if started_any {
                        tool_rounds += 1;
                    }
                    continue 'rounds;
                }
                started_any = true;
                let mut pending = PendingCall {
                    id: call.id.clone(),
                    name: call.function.name.clone(),
                    arguments: call.function.arguments.clone(),
                };
                // `apps__use_tool` becomes the call it names, so approval, the switches and
                // the screen all see the real tool.
                if self.manager.is_lazy()
                    && pending.name == apps::USE
                    && let Ok(given) = parse_arguments(&pending.arguments)
                    && let Ok((name, arguments)) = apps::target(&given)
                {
                    pending.name = name;
                    pending.arguments = arguments;
                }
                let (text, is_error, elapsed) = match parse_arguments(&pending.arguments) {
                    Err(error) => {
                        malformed += 1;
                        if malformed > 1 {
                            // Every call in the stored turn still gets a result, so the saved
                            // conversation stays valid for the next request.
                            for skipped in &calls[i..] {
                                let mut result = WireMessage::new(
                                    "tool",
                                    "Error: not run; the tool loop stopped (invalid arguments again).",
                                );
                                result.tool_call_id = Some(skipped.id.clone());
                                outcome.messages.push(result);
                            }
                            outcome.stopped = Some(format!(
                                "stopped: the model sent invalid tool arguments again ({error})"
                            ));
                            if compacted {
                                let missing =
                                    &outcome.messages[outcome.messages.len() - (calls.len() - i)..];
                                request.messages.extend_from_slice(missing);
                                outcome.compacted = Some(without_system(&request.messages));
                            }
                            return Ok(outcome);
                        }
                        let text = format!(
                            "Error: the arguments are not valid JSON ({error}). Call the tool again with a JSON object."
                        );
                        (text, true, Duration::ZERO)
                    }
                    Ok(_) if search_off && pending.name == web::SEARCH => (
                        format!("Error: {}", search_withdrawn()),
                        true,
                        Duration::ZERO,
                    ),
                    Ok(arguments) => {
                        self.run_call(&pending, arguments, approvals, approver, events)
                            .await
                    }
                };
                if !search_off
                    && pending.name == web::SEARCH
                    && is_error
                    && text.contains(web::SEARCH_DOWN)
                {
                    search_off = true;
                    tools.retain(|(name, _)| name != web::SEARCH);
                    request.params.insert("tools".into(), openai_tools(&tools));
                }
                events(LoopEvent::CallFinished {
                    call: pending.clone(),
                    text: text.clone(),
                    is_error,
                    elapsed,
                });
                let mut result = WireMessage::new("tool", text);
                result.tool_call_id = Some(pending.id.clone());
                request.messages.push(result.clone());
                outcome.messages.push(result);
            }
            if calls.iter().all(|c| apps::is_lookup(&c.function.name))
                && lookup_rounds < FREE_LOOKUP_ROUNDS
            {
                lookup_rounds += 1;
            } else {
                tool_rounds += 1;
            }
        }
    }

    fn switched_off(&self, name: &str) -> bool {
        self.disabled.is_some_and(|off| off.contains(name))
    }

    /// Summarizes the older work. A failure only shows a notice: the request then goes
    /// out as it is.
    async fn compact(
        &self,
        window: Option<Window>,
        request: &mut ChatRequest,
        events: &mut (impl FnMut(LoopEvent) + Send),
    ) -> bool {
        let Some(window) = window else {
            return false;
        };
        events(LoopEvent::Notice(
            "Context nearly full: summarizing the older work, then carrying on...".to_owned(),
        ));
        match context_fit::compact(self.client, request, window.size).await {
            Ok(done) => done,
            Err(error) => {
                events(LoopEvent::Notice(format!(
                    "Could not shorten the context: {error}"
                )));
                false
            }
        }
    }
}

/// Adds a per-request instruction without changing the saved conversation.
fn add_internet_instructions(request: &mut ChatRequest) {
    if let Some(system) = request
        .messages
        .iter_mut()
        .find(|message| message.role == "system")
    {
        system.content.push_str("\n\n");
        system.content.push_str(INTERNET_INSTRUCTIONS);
    } else {
        request
            .messages
            .insert(0, WireMessage::new("system", INTERNET_INSTRUCTIONS));
    }
}
