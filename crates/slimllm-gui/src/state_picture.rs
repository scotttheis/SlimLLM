//! The chat's picture proposal (PHASE21_DESIGN.md 21B): which card still waits for an
//! answer, the typed yes, and what Yes does to the chat.

use slimllm_mcp::picture;

use super::*;

/// What counts as a typed or spoken yes (design decision 4); compared whole.
const YES: [&str; 22] = [
    "yes",
    "y",
    "yes please",
    "yep",
    "yeah",
    "yeah sure",
    "yes do it",
    "yes draw it",
    "yes go ahead",
    "yeah go ahead",
    "ok",
    "okay",
    "sure",
    "sure go ahead",
    "do it",
    "draw it",
    "draw that",
    "go",
    "go ahead",
    "please",
    "please do",
    "absolutely",
];

/// What takes a proposal back; compared whole, so "no, make it blue" goes to the model.
const NO: [&str; 17] = [
    "no",
    "n",
    "nope",
    "nah",
    "no thanks",
    "no thank you",
    "cancel",
    "cancel it",
    "cancel that",
    "never mind",
    "nevermind",
    "forget it",
    "dont",
    "dont draw it",
    "dont draw that",
    "dont draw this",
    "no dont draw that",
];

/// The chat's own replies to Yes and Cancel.
const DRAWING: &str = "Okay";
const CANCELLED: &str = "Okay, I won't draw it.";
/// The person's line when an answer is drawn.
const DRAW_THAT: &str = "Draw that.";

/// How much of the conversation goes with a message to be drawn.
const CONTEXT_LINES: usize = 8;
const CONTEXT_CHARS: usize = 1500;

/// Lower case without punctuation: "Yes, please!" is "yes please".
fn plain(text: &str) -> String {
    let kept: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_yes(text: &str) -> bool {
    YES.contains(&plain(text).as_str())
}

fn is_no(text: &str) -> bool {
    NO.contains(&plain(text).as_str())
}

/// Whether an answer ends by offering to draw ("Want me to draw it?").
fn offers_picture(answer: &str) -> bool {
    const OFFER: [&str; 11] = [
        "want me to",
        "like me to",
        "want to see",
        "should i",
        "shall i",
        "can i",
        "may i",
        "could i",
        "ready to",
        "ready for me to",
        "how about i",
    ];
    const DRAW: [&str; 14] = [
        "draw",
        "drawing",
        "sketch",
        "illustrate",
        "illustration",
        "paint",
        "visualize",
        "picture",
        "image",
        "generate it",
        "generate this",
        "generate that",
        "create it",
        "render it",
    ];
    // The last question, with nothing longer than a remark after it.
    let Some(end) = answer.rfind('?') else {
        return false;
    };
    if answer[end..].chars().count() > 80 {
        return false;
    }
    let start = answer[..end]
        .rfind(['.', '!', '?', '\n'])
        .map_or(0, |at| at + 1);
    let question = format!(" {} ", plain(&answer[start..end]));
    let says = |words: &[&str]| words.iter().any(|w| question.contains(&format!(" {w} ")));
    says(&OFFER) && says(&DRAW)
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
        !self.anonymous && self.image.enabled && self.image.missing().is_empty()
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

    /// A typed or spoken yes on an open proposal: the line stays in the chat and is not sent
    /// to the model.
    pub(crate) fn typed_yes(&mut self, text: &str) -> Option<Action> {
        if !is_yes(text) {
            return None;
        }
        let (_, prompt) = self.open_picture()?;
        self.input.clear();
        self.push(Role::User, text);
        Some(Action::DrawPicture(prompt))
    }

    /// A typed or spoken no on an open proposal takes it back; true when it did.
    pub(crate) fn typed_no(&mut self, text: &str) -> bool {
        if !is_no(text) || self.open_picture().is_none() {
            return false;
        }
        self.input.clear();
        self.push(Role::User, text);
        self.cancel_picture();
        true
    }

    /// Yes to "Want me to draw it?": the prompt is written at once and shown for approval,
    /// whether or not the chat model would have used its picture tool.
    pub(crate) fn accept_offer(&mut self, text: &str) -> Option<Action> {
        if !is_yes(text) || !self.picture_ready() || self.draw_this_blocked().is_some() {
            return None;
        }
        let at = self.last_said()?;
        let line = &self.lines[at];
        if line.role != Role::Assistant || !offers_picture(&line.text) {
            return None;
        }
        self.input.clear();
        self.draw_line(at, Some(text.to_owned()))
    }

    /// The newest line with words of the person or the model.
    fn last_said(&self) -> Option<usize> {
        self.lines.iter().rposition(|line| {
            let text = line.text.trim();
            match line.role {
                Role::User => !text.is_empty() && !is_no(text) && text != DRAW_THAT,
                Role::Assistant => !text.is_empty() && text != DRAWING && text != CANCELLED,
                Role::Tool | Role::Info => false,
            }
        })
    }

    /// The conversation up to line `at`, written out for the prompt writer.
    fn conversation_to(&self, at: usize) -> String {
        let mut said: Vec<String> = self.lines[..=at]
            .iter()
            .rev()
            .filter_map(|line| {
                let who = match line.role {
                    Role::User => "Person",
                    Role::Assistant => "Assistant",
                    Role::Tool | Role::Info => return None,
                };
                let text = line.text.trim();
                let short: String = text.chars().take(CONTEXT_CHARS).collect();
                (!text.is_empty()).then(|| format!("{who}: {short}"))
            })
            .take(CONTEXT_LINES)
            .collect();
        said.reverse();
        said.join("\n\n")
    }

    /// Why Draw this cannot be pressed now.
    pub(crate) fn draw_this_blocked(&self) -> Option<String> {
        if let Some(reason) = self.draw_line_blocked() {
            return Some(reason);
        }
        (self.input.trim().is_empty() && self.last_said().is_none())
            .then(|| "Type a message first.".into())
    }

    /// Why nothing said can be drawn now.
    pub(crate) fn draw_line_blocked(&self) -> Option<String> {
        if self.anonymous {
            return Some(crate::anonymous::NO_PICTURES.into());
        }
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
        None
    }

    /// Draw this: the words in the box, or with an empty box the last thing said, by either
    /// side. The card then asks whether that is what was meant.
    pub(crate) fn start_draw_this(&mut self) -> Option<Action> {
        if self.draw_this_blocked().is_some() {
            return None;
        }
        let typed = self.input.trim().to_owned();
        if typed.is_empty() {
            return self.draw_line(self.last_said()?, None);
        }
        self.input.clear();
        self.push(Role::User, typed);
        self.draw_line(self.lines.len() - 1, None)
    }

    /// Asks for a picture prompt of line `at` and lets an empty answer wait for the card.
    /// `reply` is what the person said to it.
    pub(crate) fn draw_line(&mut self, at: usize, reply: Option<String>) -> Option<Action> {
        if self.draw_line_blocked().is_some() {
            return None;
        }
        let request = self.lines.get(at)?.text.clone();
        let conversation = self.conversation_to(at);
        // The person's own last words need no second line.
        if reply.is_some() || at + 1 != self.lines.len() || self.lines[at].role != Role::User {
            self.push(Role::User, reply.unwrap_or_else(|| DRAW_THAT.into()));
        }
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
            conversation,
            approvals: self.tools.approvals.clone(),
        }))
    }

    /// Cancel, from the button, typed or spoken: the card stays without its buttons.
    pub(crate) fn cancel_picture(&mut self) {
        self.push(Role::Assistant, CANCELLED);
        self.dirty = true;
        self.picture_change = None;
    }

    /// Yes, from the button or typed: says "Okay" and switches to Images. The backend then
    /// starts the new picture conversation and presses Send (`Action::DrawPicture`).
    pub(crate) fn approve_picture(&mut self) {
        self.push(Role::Assistant, DRAWING);
        self.dirty = true;
        self.picture_change = None;
        self.select_tool(Tool::Images);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_to_draw_are_told_from_other_questions() {
        for offer in [
            "A cat in the rain. Want me to draw it?",
            "Here it is:\n\"Cyberpunk cat\"\n\nShould I draw this one, or change it?",
            "Would you like me to turn that into a picture? Just say so.",
        ] {
            assert!(offers_picture(offer), "{offer}");
        }
        for other in [
            "Do you like to draw?",
            "Want me to look up the withdrawal rules?",
            "I can draw it.",
            "Want me to draw it? No, first let me tell you a very long story about how the \
             picture came to be and what happened to it afterwards.",
        ] {
            assert!(!offers_picture(other), "{other}");
        }
    }

    #[test]
    fn yes_and_no_are_whole_answers() {
        assert!(is_yes("Yes, please!") && is_yes(" Draw it. "));
        assert!(is_no("Don't draw that.") && is_no("Never mind"));
        assert!(!is_no("No, make it blue") && !is_yes("yes but at night"));
    }
}
