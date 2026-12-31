//! Running one tool call: lookup, approval and the call itself.

use super::*;

impl ToolLoop<'_> {
    /// The first call of the round that proposes a usable picture prompt, and the prompt.
    pub(super) fn proposed_picture(&self, calls: &[ToolCall]) -> Option<(usize, String)> {
        if !self.picture {
            return None;
        }
        calls.iter().enumerate().find_map(|(i, call)| {
            if call.function.name != picture::TOOL {
                return None;
            }
            let arguments = parse_arguments(&call.function.arguments).ok()?;
            let prompt = picture::clean(arguments.get("prompt")?.as_str()?)?;
            Some((i, prompt))
        })
    }

    /// Approval, then the call. Returns what the model receives.
    pub(super) async fn run_call(
        &self,
        call: &PendingCall,
        arguments: JsonObject,
        approvals: &mut ChatApprovals,
        approver: &mut impl Approver,
        events: &mut (impl FnMut(LoopEvent) + Send),
    ) -> (String, bool, Duration) {
        // A usable prompt ended the turn before this; what gets here has none.
        if self.picture && call.name == picture::TOOL {
            return (
                "Error: `prompt` is missing or empty. Call the tool again with the picture's description."
                    .into(),
                true,
                Duration::ZERO,
            );
        }
        if let Some(web) = self.web
            && WebTools::handles(&call.name)
        {
            events(LoopEvent::CallStarted(call.clone()));
            let started = Instant::now();
            return match web.call(&call.name, &arguments).await {
                Ok(text) => (text, false, started.elapsed()),
                Err(error) => (format!("Error: {error}"), true, started.elapsed()),
            };
        }
        if let Some(computer) = self.computer
            && ComputerTools::handles(&call.name)
        {
            events(LoopEvent::CallStarted(call.clone()));
            let started = Instant::now();
            return match computer.call(&call.name, &arguments).await {
                Ok(text) => (text, false, started.elapsed()),
                Err(error) => (format!("Error: {error}"), true, started.elapsed()),
            };
        }
        if let Some(avatar) = self.avatar
            && AvatarTools::handles(&call.name)
        {
            events(LoopEvent::CallStarted(call.clone()));
            let started = Instant::now();
            return match avatar.call(&call.name, &arguments).await {
                Ok(text) => (text, false, started.elapsed()),
                Err(error) => (format!("Error: {error}"), true, started.elapsed()),
            };
        }
        if self.manager.is_lazy() && apps::is_lookup(&call.name) {
            events(LoopEvent::CallStarted(call.clone()));
            let started = Instant::now();
            let off = |name: &str| self.switched_off(name);
            return match apps::look_up(self.manager, &call.name, &arguments, off).await {
                Ok(text) => (text, false, started.elapsed()),
                Err(error) => (format!("Error: {error}"), true, started.elapsed()),
            };
        }
        // A tool switched off for this chat is refused even if the model names it anyway
        // (from an earlier turn or made up); it never reaches approval or the server.
        if self.switched_off(&call.name)
            || (!self.manager.is_lazy() && self.enabled.is_some_and(|on| !on.contains(&call.name)))
        {
            return (
                format!(
                    "Error: the tool '{}' is switched off for this chat.",
                    call.name
                ),
                true,
                Duration::ZERO,
            );
        }
        let Some((entry, tool)) = self.manager.resolve(&call.name) else {
            return (
                format!("Error: there is no tool named '{}'.", call.name),
                true,
                Duration::ZERO,
            );
        };
        if self.manager.is_lazy()
            && let Err(error) = self.manager.ensure_started(&entry.name).await
        {
            return (format!("Error: {error}"), true, Duration::ZERO);
        }
        let allowed = entry.auto_approved(&tool) || approvals.always.contains(&call.name) || {
            match approver.approve(call).await {
                Approval::Once => true,
                Approval::AlwaysThisChat => {
                    approvals.always.insert(call.name.clone());
                    true
                }
                Approval::Deny => false,
            }
        };
        if !allowed {
            return (
                "Error: the user denied this tool call.".into(),
                true,
                Duration::ZERO,
            );
        }
        events(LoopEvent::CallStarted(call.clone()));
        let started = Instant::now();
        match self.manager.call_tool(&call.name, Some(arguments)).await {
            Ok(result) => {
                let is_error = result.is_error == Some(true);
                let text = result_text(&result);
                let text = if is_error {
                    format!("Error: {text}")
                } else {
                    text
                };
                (text, is_error, started.elapsed())
            }
            Err(error) => (format!("Error: {error}"), true, started.elapsed()),
        }
    }
}

/// The tool results of a round that proposed a picture: only call `chosen` counts.
pub(super) fn picture_results(
    calls: &[ToolCall],
    chosen: usize,
    events: &mut (impl FnMut(LoopEvent) + Send),
) -> Vec<WireMessage> {
    calls
        .iter()
        .enumerate()
        .map(|(i, call)| {
            let pending = PendingCall {
                id: call.id.clone(),
                name: call.function.name.clone(),
                arguments: call.function.arguments.clone(),
            };
            let text = if i == chosen {
                events(LoopEvent::CallStarted(pending.clone()));
                picture::RESULT_TEXT
            } else {
                "Not run: a picture was proposed."
            };
            let mut result = WireMessage::new("tool", text);
            result.tool_call_id = Some(pending.id.clone());
            events(LoopEvent::CallFinished {
                call: pending,
                text: text.to_owned(),
                is_error: false,
                elapsed: Duration::ZERO,
            });
            result
        })
        .collect()
}
