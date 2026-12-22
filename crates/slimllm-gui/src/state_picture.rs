//! The chat's picture proposal (PHASE21_DESIGN.md 21B): which card still waits for an
//! answer, the typed yes, and what Yes does to the chat.

use slimllm_mcp::picture;

use super::*;

/// What counts as a typed yes (design decision 4); compared whole.
const YES: [&str; 13] = [
    "yes",
    "y",
    "yes please",
    "yep",
    "yeah",
    "ok",
    "okay",
    "sure",
    "do it",
    "draw it",
    "go",
    "go ahead",
    "please do",
];

fn is_yes(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    YES.contains(&text.trim_end_matches(['.', '!']))
}

/// The proposed prompt, if this tool block is an accepted proposal.
pub(crate) fn proposed_prompt(block: &ToolBlock) -> Option<String> {
    if block.name != picture::TOOL || block.result.as_deref() != Some(picture::RESULT_TEXT) {
        return None;
    }
    let arguments: serde_json::Value = serde_json::from_str(&block.arguments).ok()?;
    picture::clean(arguments.get("prompt")?.as_str()?)
}

impl GuiState {
    /// Images is set up in this window, so the chat model is offered the picture tool.
    pub(crate) fn picture_ready(&self) -> bool {
        self.image.enabled && self.image.missing().is_empty()
    }

    /// The newest proposal nobody has answered: its line index and prompt.
    pub(crate) fn open_picture(&self) -> Option<(usize, String)> {
        for (index, line) in self.lines.iter().enumerate().rev() {
            match line.role {
                Role::User | Role::Assistant => return None,
                Role::Tool => {
                    if let Some(prompt) = line.tool.as_ref().and_then(proposed_prompt) {
                        return Some((index, prompt));
                    }
                }
                Role::Info => {}
            }
        }
        None
    }

    /// Change was pressed on the card that is still open.
    pub(crate) fn changing_picture(&self) -> bool {
        self.picture_change.is_some()
            && self.open_picture().is_some_and(|(index, _)| {
                self.lines[index].tool.as_ref().map(|t| &t.call_id) == self.picture_change.as_ref()
            })
    }

    /// A typed yes on an open proposal: the line stays in the chat and is not sent to the
    /// model.
    pub(crate) fn typed_yes(&mut self, text: &str) -> Option<Action> {
        if !is_yes(text) {
            return None;
        }
        let (_, prompt) = self.open_picture()?;
        self.input.clear();
        self.push(Role::User, text);
        Some(Action::DrawPicture(prompt))
    }

    /// The words Draw this turns into a picture prompt, and whether they are the box's:
    /// the box, else the last user message.
    fn draw_this_text(&self) -> Option<(String, bool)> {
        let typed = self.input.trim();
        if !typed.is_empty() {
            return Some((typed.to_owned(), true));
        }
        let last = self.lines.iter().rev().find(|l| l.role == Role::User)?;
        Some((last.text.clone(), false))
    }

    /// Why Draw this cannot be pressed now.
    pub(crate) fn draw_this_blocked(&self) -> Option<String> {
        if self.streaming.is_some() {
            return Some("Wait for the answer to finish, or press Stop.".into());
        }
        if self.context.compacting.is_some() {
            return Some("Wait until the chat is compacted.".into());
        }
        if let Some(reason) = self.pictures_hold_card() {
            return Some(reason.into());
        }
        #[cfg(feature = "audio")]
        if let Some(reason) = self.chat_lease_reason() {
            return Some(reason);
        }
        self.draw_this_text()
            .is_none()
            .then(|| "Type a message first.".into())
    }

    /// Draw this: the words are shown as the user's line and an empty answer waits for
    /// the card. The box is cleared only when its words were used.
    pub(crate) fn start_draw_this(&mut self) -> Option<Action> {
        if self.draw_this_blocked().is_some() {
            return None;
        }
        let (request, from_box) = self.draw_this_text()?;
        if from_box {
            self.input.clear();
        }
        self.push(Role::User, request.clone());
        self.answer_start = self.lines.len();
        self.push(Role::Assistant, "");
        self.next_id += 1;
        self.streaming = Some(self.next_id);
        self.continuing_answer = false;
        self.picture_change = None;
        Some(Action::DrawThis(DrawThis {
            id: self.next_id,
            keep_model_selection: self.model_list.keep_selection,
            model: self.settings.model.clone(),
            request,
            approvals: self.tools.approvals.clone(),
        }))
    }

    /// Yes, from the button or typed: says "Okay" and switches to Images. The backend then
    /// starts the new picture conversation and presses Send (`Action::DrawPicture`).
    pub(crate) fn approve_picture(&mut self) {
        self.push(Role::Assistant, "Okay");
        self.dirty = true;
        self.picture_change = None;
        self.select_tool(Tool::Images);
    }
}
