//! Edits to the open chat, one message at a time, and
//! Resume. A turn is a user line and everything after it up to the next user line (the
//! answer, tool calls and tool results); it is always cut as a whole, so a saved chat
//! stays sendable.

use crate::state::{Action, GuiState, Role};

impl GuiState {
    /// Why chat edits are unavailable now, or `None`.
    pub fn edit_blocked(&self) -> Option<&'static str> {
        if self.streaming.is_some() {
            return Some("An answer is being written. Stop it first.");
        }
        if self.tools.approval.is_some()
            || self.server_requests.active.is_some()
            || self.editing.is_some()
        {
            return Some("Finish the open edit or dialog first.");
        }
        None
    }

    /// Index of the user line that starts the turn line `index` belongs to.
    fn turn_start(&self, index: usize) -> Option<usize> {
        let last = index.min(self.lines.len().checked_sub(1)?);
        (0..=last).rev().find(|&i| self.lines[i].role == Role::User)
    }

    /// One past the last line of the turn starting at `user`.
    fn turn_end(&self, user: usize) -> usize {
        (user + 1..self.lines.len())
            .find(|&i| self.lines[i].role == Role::User)
            .unwrap_or(self.lines.len())
    }

    /// Why line `index` cannot be edited now, or `None`. Questions and answers with text
    /// can be edited.
    pub fn edit_line_blocked(&self, index: usize) -> Option<&'static str> {
        if let Some(reason) = self.edit_blocked() {
            return Some(reason);
        }
        let ok = self
            .lines
            .get(index)
            .is_some_and(|l| matches!(l.role, Role::User | Role::Assistant) && !l.text.is_empty());
        (!ok).then_some("There is no text to edit.")
    }

    /// Why line `index` cannot be redone now, or `None`. Redo asks the model again from
    /// this turn on, so it only exists for the last turn.
    pub fn redo_line_blocked(&self, index: usize) -> Option<&'static str> {
        if let Some(reason) = self.edit_blocked() {
            return Some(reason);
        }
        if let Some(reason) = self.pictures_hold_card() {
            return Some(reason);
        }
        let Some(user) = self.turn_start(index) else {
            return Some("There is no question to ask again.");
        };
        (self.turn_end(user) != self.lines.len()).then_some("Only the last answer can be redone.")
    }

    /// Why line `index` cannot be removed now, or `None`.
    pub fn remove_line_blocked(&self, index: usize) -> Option<&'static str> {
        if let Some(reason) = self.edit_blocked() {
            return Some(reason);
        }
        let ok = self
            .lines
            .get(index)
            .is_some_and(|l| matches!(l.role, Role::User | Role::Assistant));
        (!ok).then_some("This line cannot be removed.")
    }

    /// Redo: drop the answer of the turn (with its tool calls and results) and ask again.
    pub fn redo_line(&mut self, index: usize) -> Option<Action> {
        if self.redo_line_blocked(index).is_some() {
            return None;
        }
        let user = self.turn_start(index)?;
        if !self.agents_ready() {
            return None;
        }
        self.lines.truncate(user + 1);
        self.dirty = true;
        Some(self.start_request())
    }

    /// Remove a question (with its whole turn) or only an answer (the question stays). A
    /// removed question goes back into the input box, so it can be changed and resent.
    pub fn remove_line(&mut self, index: usize) {
        if self.remove_line_blocked(index).is_some() {
            return;
        }
        let Some(user) = self.turn_start(index) else {
            return;
        };
        let end = self.turn_end(user);
        let from = if self.lines[index].role == Role::User {
            user
        } else {
            user + 1
        };
        let removed: Vec<_> = self.lines.drain(from..end).collect();
        if from == user {
            self.restore_question(removed[0].text.clone());
        }
        self.dirty = true;
    }

    /// Edit a question or an answer in place, right in the chat.
    pub fn begin_edit_line(&mut self, index: usize) {
        if self.edit_line_blocked(index).is_none() {
            self.editing = Some((index, self.lines[index].text.clone()));
        }
    }

    /// Ends the in-place edit; with `save`, the line becomes the edited text and the model
    /// sees it from the next request on.
    pub fn finish_edit_answer(&mut self, save: bool) {
        let Some((index, text)) = self.editing.take() else {
            return;
        };
        if save && let Some(line) = self.lines.get_mut(index) {
            line.text = text;
            self.dirty = true;
        }
    }

    /// Message actions are available (nothing streams, no dialog or edit is open).
    pub fn edit_blocked_for_buttons(&self) -> bool {
        self.edit_blocked().is_none()
    }

    pub(crate) fn continue_line_blocked(&self, index: usize) -> Option<&'static str> {
        if let Some(reason) = self.edit_blocked() {
            return Some(reason);
        }
        if let Some(reason) = self.pictures_hold_card() {
            return Some(reason);
        }
        if self.lines.iter().rposition(|line| line.role != Role::Info) != Some(index) {
            return Some("Only the final answer can be continued.");
        }
        let line = &self.lines[index];
        if line.role != Role::Assistant
            || line.text.is_empty()
            || !line.tool_calls.is_empty()
            || self.turn_start(index).is_none()
        {
            return Some("Continue needs an answer with text.");
        }
        None
    }

    pub(crate) fn continue_line(&mut self, index: usize) -> Option<Action> {
        if self.continue_line_blocked(index).is_some() || !self.agents_ready() {
            return None;
        }
        self.lines.truncate(index + 1);
        Some(self.continue_request())
    }

    /// Why Resume is unavailable, or `None`. It can be clicked any time something has
    /// been said and nothing is being written.
    pub fn resume_blocked(&self) -> Option<&'static str> {
        if let Some(reason) = self.edit_blocked() {
            return Some(reason);
        }
        if let Some(reason) = self.pictures_hold_card() {
            return Some(reason);
        }
        self.lines
            .iter()
            .all(|l| l.role != Role::User)
            .then_some("Nothing to continue yet.")
    }

    /// Resume: the model carries on writing its last answer as if it had never stopped.
    /// If the chat ends with a question (or tool results), it answers that instead.
    pub fn resume_chat(&mut self) -> Option<Action> {
        if self.resume_blocked().is_some() {
            return None;
        }
        let last = self
            .lines
            .iter()
            .rposition(|line| line.role != Role::Info)?;
        if self.lines[last].role == Role::Assistant && !self.lines[last].text.is_empty() {
            return self.continue_line(last);
        }
        if !self.agents_ready() {
            return None;
        }
        // Notes such as "Cancelled." are not part of the conversation.
        while self.lines.last().is_some_and(|l| l.role == Role::Info) {
            self.lines.pop();
        }
        self.dirty = true;
        let last = self.lines.last()?;
        if last.role == Role::Assistant && last.text.is_empty() && last.tool_calls.is_empty() {
            self.lines.pop();
        }
        Some(self.start_request())
    }
}

#[cfg(test)]
#[path = "edits_tests.rs"]
mod mock_tests;

#[cfg(test)]
mod tests {
    use slimllm_core::client::ClientSettings;

    use crate::state::{Action, ChatLine, GuiState, Role};

    fn state() -> GuiState {
        let mut state = GuiState::new(ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        });
        state.lines.clear();
        for (role, text) in [
            (Role::User, "first"),
            (Role::Assistant, "one"),
            (Role::User, "second"),
            (Role::Assistant, "two"),
        ] {
            state.lines.push(ChatLine::new(role, text));
        }
        state
    }

    fn texts(state: &GuiState) -> Vec<&str> {
        state.lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn redo_replaces_the_last_answer_and_resends_the_question() {
        let mut state = state();
        assert!(state.redo_line_blocked(1).is_some());
        let Some(Action::Send(out)) = state.redo_line(3) else {
            panic!("no request");
        };
        assert_eq!(texts(&state), ["first", "one", "second", ""]);
        assert!(state.streaming.is_some() && state.dirty);
        assert_eq!(out.request.messages.last().unwrap().content, "second");
        assert!(!out.continue_last);
    }

    #[test]
    fn redo_from_the_question_works_too() {
        let mut state = state();
        assert!(state.redo_line(2).is_some());
        assert_eq!(texts(&state), ["first", "one", "second", ""]);
    }

    #[test]
    fn remove_drops_an_answer_or_a_whole_turn_anywhere() {
        let mut state = state();
        state.remove_line(1);
        assert_eq!(texts(&state), ["first", "second", "two"]);
        assert!(state.input.is_empty());
        state.remove_line(1);
        assert_eq!(texts(&state), ["first"]);
        assert!(state.dirty);
        // The removed question is back in the input box, ready to change and resend.
        assert_eq!(state.input, "second");
    }

    #[test]
    fn tool_turns_are_removed_as_a_whole() {
        let mut state = state();
        state.lines.push(ChatLine::new(Role::Tool, ""));
        state
            .lines
            .push(ChatLine::new(Role::Assistant, "after tool"));
        state.remove_line(3);
        assert_eq!(texts(&state), ["first", "one", "second"]);
    }

    #[test]
    fn resume_continues_the_last_answer() {
        let mut state = state();
        state.push(Role::Info, "Cancelled.");
        let Some(Action::Send(out)) = state.resume_chat() else {
            panic!("no request");
        };
        assert!(out.continue_last);
        let last = out.request.messages.last().unwrap();
        assert_eq!(
            (last.role.as_str(), last.content.as_str()),
            ("assistant", "two")
        );
        // No new line: the new words are appended to the old answer.
        assert_eq!(texts(&state), ["first", "one", "second", "two"]);
        assert!(state.streaming.is_some());
    }

    #[test]
    fn resume_answers_a_chat_that_ends_with_a_question() {
        let mut state = state();
        state.remove_line(3);
        let Some(Action::Send(out)) = state.resume_chat() else {
            panic!("no request");
        };
        assert!(!out.continue_last);
        assert_eq!(out.request.messages.last().unwrap().content, "second");
        assert_eq!(texts(&state), ["first", "one", "second", ""]);
    }

    #[test]
    fn edited_lines_are_what_the_model_sees() {
        let mut state = state();
        state.begin_edit_line(3);
        assert_eq!(state.editing.as_ref().map(|e| e.1.as_str()), Some("two"));
        state.editing.as_mut().unwrap().1 = "changed".into();
        state.finish_edit_answer(true);
        assert_eq!(state.history().last().unwrap().content, "changed");
        state.begin_edit_line(0);
        state.editing.as_mut().unwrap().1 = "FIRST".into();
        state.finish_edit_answer(true);
        state.begin_edit_line(0);
        state.finish_edit_answer(false);
        assert_eq!(texts(&state), ["FIRST", "one", "second", "changed"]);
    }

    #[test]
    fn nothing_changes_while_streaming() {
        let mut state = state();
        state.streaming = Some(1);
        assert!(state.redo_line(3).is_none());
        assert!(state.resume_chat().is_none());
        state.remove_line(2);
        assert_eq!(state.lines.len(), 4);
        assert!(!state.dirty);
    }
}
