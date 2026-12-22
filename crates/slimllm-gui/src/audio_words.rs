//! State and backend requests for the Audio Word Replacer.

use std::collections::HashSet;

use slimllm_audio::session::Session;
use slimllm_audio::words::WordRule;

use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::audio_state::{AudioAction, AudioState};
use crate::state::Action;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordAction {
    ListNames,
    LoadList(String),
    SaveList { name: String, rules: Vec<WordRule> },
    Apply { rules: Vec<WordRule> },
}

#[derive(Debug)]
pub enum WordReply {
    ListNames(Result<Vec<String>, String>),
    ListLoaded {
        name: String,
        result: Result<Vec<WordRule>, String>,
    },
    ListSaved {
        name: String,
        result: Result<Vec<String>, String>,
    },
    Applied(Result<Vec<String>, String>),
}

#[derive(Clone, Debug, Default)]
pub struct AudioWordsState {
    pub open: bool,
    pub rules: Vec<WordRule>,
    pub list_names: Vec<String>,
    pub list_name: String,
    pub selected_list: Option<String>,
    pub changed_line_ids: HashSet<String>,
    pub message: Option<String>,
}

impl AudioWordsState {
    /// Open the window and ask the backend for saved list names unless a busy guard blocks it.
    pub fn request_open(&mut self, blocked_message: Option<&str>) -> Option<WordAction> {
        if let Some(message) = blocked_message {
            self.message = Some(message.to_owned());
            return None;
        }
        self.open = true;
        self.message = None;
        Some(WordAction::ListNames)
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn request_load_selected(&mut self, blocked_message: Option<&str>) -> Option<WordAction> {
        if let Some(message) = blocked_message {
            self.message = Some(message.to_owned());
            return None;
        }
        let Some(name) = self.selected_list.clone() else {
            self.message = Some("Choose a saved word list first.".into());
            return None;
        };
        Some(WordAction::LoadList(name))
    }

    pub fn request_save(&mut self, blocked_message: Option<&str>) -> Option<WordAction> {
        if let Some(message) = blocked_message {
            self.message = Some(message.to_owned());
            return None;
        }
        let name = self.list_name.trim();
        if name.is_empty() {
            self.message = Some("Enter a name for the word list.".into());
            return None;
        }
        Some(WordAction::SaveList {
            name: name.to_owned(),
            rules: self.rules.clone(),
        })
    }

    pub fn request_apply(&mut self, blocked_message: Option<&str>) -> Option<WordAction> {
        if let Some(message) = blocked_message {
            self.message = Some(message.to_owned());
            return None;
        }
        self.changed_line_ids.clear();
        self.message = None;
        Some(WordAction::Apply {
            rules: self.rules.clone(),
        })
    }

    pub fn on_reply(&mut self, reply: WordReply) {
        match reply {
            WordReply::ListNames(Ok(names)) => {
                if self
                    .selected_list
                    .as_ref()
                    .is_some_and(|selected| !names.contains(selected))
                {
                    self.selected_list = None;
                }
                self.list_names = names;
                self.message = None;
            }
            WordReply::ListNames(Err(error)) => self.message = Some(error),
            WordReply::ListLoaded { name, result } => match result {
                Ok(rules) => {
                    self.list_name.clone_from(&name);
                    self.selected_list = Some(name);
                    self.rules = rules;
                    self.message = None;
                }
                Err(error) => self.message = Some(error),
            },
            WordReply::ListSaved { name, result } => match result {
                Ok(names) => {
                    self.list_names = names;
                    self.selected_list = Some(name.clone());
                    self.list_name = name.clone();
                    self.message = Some(format!("Saved word list '{name}'."));
                }
                Err(error) => self.message = Some(error),
            },
            WordReply::Applied(result) => self.on_apply_finished(result),
        }
    }

    pub fn on_apply_finished(&mut self, result: Result<Vec<String>, String>) {
        match result {
            Ok(line_ids) => {
                self.changed_line_ids = line_ids.into_iter().collect();
                let count = self.changed_line_ids.len();
                self.message = Some(format!("{count} lines changed."));
            }
            Err(error) => self.message = Some(error),
        }
    }
}

/// Apply ordered rules to the working session, persisting edits through its stale-aware API.
/// Returns precisely the line IDs whose text changed.
pub fn apply_rules_to_session(
    session: &mut Session,
    rules: &[WordRule],
) -> Result<Vec<String>, String> {
    session
        .apply_word_rules(rules)
        .map_err(|error| error.to_string())
}

impl AudioState {
    pub fn request_word_action(&mut self, action: WordAction) -> Option<Action> {
        if let Some(reason) = blocked_reason(self, GuardedOperation::WordReplacer) {
            self.words.message = Some(reason.into());
            return None;
        }
        if self.busy {
            self.words.message = Some("Wait for the current Audio operation".into());
            return None;
        }
        self.busy = true;
        Some(Action::Audio(AudioAction::Words(action)))
    }
}

#[cfg(test)]
#[path = "audio_words_tests.rs"]
mod tests;
